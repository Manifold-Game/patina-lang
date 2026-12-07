//! The glue the ninth slice added: things made and found in the world. Spawning
//! (`entity.reserve-ids` and a spawn op), where a placed thing is, the entity a
//! world's components are on, and the engine's path follower
//! (`manifold:entity/brain`).

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{BinOp, Expr, Function, Inst, Local, MemTy, Module, Operand, UnOp, ValTy};

use crate::bindings::Lowering;
use crate::glue::{Glue, fill};

/// `(prefab key, len, x, y, z) -> (handle, lasting id)`: the handle is 0 until the
/// entity exists.
pub const SPAWN: &str = "patina.host.spawn";
/// `(lasting id) -> (x, y, z)`.
pub const PLACED_POSITION: &str = "patina.host.placed.position";
/// `() -> (handle, lasting id)`.
pub const WORLD_CARRIER: &str = "patina.host.world.carrier";
/// `(peer, high, low, body, body id, kind, len) -> team`: the team of `kind` the
/// player is on, by its lasting id; 0 when none.
pub const TEAM_OF: &str = "patina.host.team.of";
/// `(peer, high, low, body, body id, kind, len) -> (list, n)`: the teams of `kind`
/// the player is on, by their lasting ids, in the order they joined, through the
/// run's own changes [M6; client-team].
pub const TEAMS_OF_KIND: &str = "patina.host.teams.of_kind";
/// `(team, peer, high, low, body, body id) -> status`: -1 when the join is drafted,
/// else the case of the prelude's `TeamError` [M6; client-team].
pub const TEAM_JOIN: &str = "patina.host.team.join";
/// `(team, peer, high, low, body, body id)`: the player off the team, drafted.
pub const TEAM_LEAVE: &str = "patina.host.team.leave";
/// `(team)`: the team ended, drafted.
pub const TEAM_DISBAND: &str = "patina.host.team.disband";
/// `(kind, len, has_player, peer, high, low, body, body id) -> (status, team)`: a new
/// team's lasting id [base-lib-4, E14].
pub const TEAM_CREATE: &str = "patina.host.team.create";
/// The engine's `other` codes of a join it would refuse at the commit, as the
/// prelude's `TeamError` numbers them after `gone` (0).
const JOIN_REFUSALS: [(&str, i32); 3] = [
    ("already-member", 1),
    ("one-per-player", 2),
    ("too-many-teams", 3),
];
/// `(peer, high, low, body, body id) -> (handle, id)`: the carrier of the player's
/// realm.
pub const PLAYER_REALM: &str = "patina.host.player.realm";
/// `carrier_id(handle) -> id`: the lasting id of a realm's or the world's carrier
/// the engine just named (`entity.ref-of`). A refused read fails the run, and so
/// does a carrier that is gone ([`crate::glue::Glue::carrier_id_fn`]).
pub const CARRIER_ID: &str = "patina.host.carrier_id";
/// `(handle, lasting id, path's lasting id)`: at the follower's own speed.
pub const PATH_FOLLOW: &str = "patina.host.path.follow";
/// `(handle, lasting id, path's lasting id, whether a speed is given, the speed)`:
/// a `follow` that names a speed [tier 1].
pub const PATH_FOLLOW_AT: &str = "patina.host.path.follow.at";
/// `(handle, lasting id)`: the follower stops where it is [tier 1].
pub const PATH_PAUSE: &str = "patina.host.path.pause";
/// `(handle, lasting id) -> progress`.
pub const PATH_PROGRESS: &str = "patina.host.path.progress";
/// `(handle, lasting id) -> path's lasting id`: the entity as a path, 0 when it is
/// none [tier 1].
pub const ENTITY_PATH: &str = "patina.host.entity.path";
/// `(path's lasting id) -> (points, how many)`: the path's corners as places in the
/// world, a list of `Vec3`s [tier 1].
pub const PATH_POINTS: &str = "patina.host.path.points";
/// The engine's key of a placed path's component (`manifold_nav::PATH_KEY`): what
/// `brain.follow-path` asks of the entity it is given.
pub const PATH_COMPONENT: &str = "manifold-nav:path";

/// A part a spawn's `with:` starts: its key, and its encoded vars (pointer and length)
/// when it has any.
type PartStart = (Vec<u8>, Option<(Local, Local)>);

/// [`SPAWN`] for a player: `(key, len, x, y, z, owner: Player?) -> (handle, lasting
/// id)`, the owner as a `Player?` is everywhere (whether there is one, then the
/// player's five values).
pub const SPAWN_OWNED: &str = "patina.host.spawn.owned";
/// `world.spawn(…, with: Bug(…))`, or `with: [Bug(…), Glow(…)]`: one per list of
/// components and sets of vars given, `patina.host.spawn_with.<component>.<mask>`,
/// a further `.<component>.<mask>` for each further component [TIER-2 D6; reach;
/// the owner's decision 7, 2026-12-04].
pub const SPAWN_WITH: &str = "patina.host.spawn_with.";

/// The spawn-with function for components `groups`, each its index and the mask
/// of its vars given, in the list's order.
pub fn spawn_with_name(groups: &[(i64, i64)]) -> String {
    let parts: Vec<String> = groups
        .iter()
        .map(|(ci, mask)| format!("{ci}.{mask}"))
        .collect();
    format!("{SPAWN_WITH}{}", parts.join("."))
}

/// The components and masks a spawn-with function's name says, in order.
pub fn spawn_with_of(name: &str) -> Option<Vec<(usize, u64)>> {
    let rest = name.strip_prefix(SPAWN_WITH)?;
    let words: Vec<&str> = rest.split('.').collect();
    if words.is_empty() || !words.len().is_multiple_of(2) {
        return None;
    }
    words
        .chunks(2)
        .map(|pair| Some((pair[0].parse().ok()?, pair[1].parse::<i64>().ok()? as u64)))
        .collect()
}

/// What is said of anything asked of an entity that a run has just spawned, other
/// than a call the compiler could hold until it exists.
pub const PENDING: &str = "the entity was spawned in this run and exists from the next tick: only a call that gives nothing is held until then; ask this after a `wait`";

/// `(site, low, high, subject) -> value`: a whole number from `low` to `high`, both
/// in, drawn from the world's seed for the run's subject at `site`, and the run's
/// count of draws [T4].
pub const RANDOM: &str = "patina.world.random";
/// `(kind, len, count, reason, len) -> (held, kind, len, count)`: new items of a
/// kind from the experience, a held stack [B7].
pub const STACK_MINT: &str = "patina.stack.mint";
/// `Loot.roll(table)` [B7; blocks-1 E2].
pub const LOOT_ROLL: &str = "patina.loot.roll";

/// `(high, low) -> (ptr, len)`: a player's lasting id as the text of a UUID,
/// `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`, lowercase: `high` is its first eight
/// bytes, big-endian, as the engine's `player-id` says [rung 13].
pub const PLAYER_ID: &str = "patina.player.id";

/// [`PLAYER_ID`]: thirty-six bytes, each hex digit from the top of its half down,
/// a dash before the ninth, thirteenth, seventeenth and twenty-first digit.
pub fn player_id_fn() -> Function {
    let mut b = FnBuilder::new(
        PLAYER_ID,
        vec![ValTy::I64, ValTy::I64],
        vec![ValTy::I32, ValTy::I32],
    );
    let halves = [b.param(0), b.param(1)];
    let buf = b.call_fn(
        patina_ir::runtime::ALLOC,
        vec![i32c(36), i32c(1)],
        &[ValTy::I32],
    )[0];
    let mut at = 0u32;
    for digit in 0..32u32 {
        if matches!(digit, 8 | 12 | 16 | 20) {
            b.store(MemTy::U8, l(buf), at, i32c(i32::from(b'-')));
            at += 1;
        }
        let half = halves[(digit / 16) as usize];
        let shift = 60 - 4 * i64::from(digit % 16);
        let moved = b.bin64(BinOp::ShrU, l(half), i64c(shift));
        let nib = b.bin64(BinOp::And, l(moved), i64c(15));
        let nib = b.un(UnOp::Wrap, ValTy::I64, l(nib));
        // `0`–`9`, then `a`–`f`: 39 more past nine.
        let over = b.bin32(BinOp::GtS, l(nib), i32c(9));
        let past = b.bin32(BinOp::Mul, l(over), i32c(39));
        let ch = b.bin32(BinOp::Add, l(nib), i32c(48));
        let ch = b.bin32(BinOp::Add, l(ch), l(past));
        b.store(MemTy::U8, l(buf), at, l(ch));
        at += 1;
    }
    b.ret(vec![l(buf), i32c(36)]);
    b.finish()
}

/// `(handle, id) -> (list, n)`: the players an entity stands for, a list of
/// `Player`s (five values each, found as they are now): a team's members in join
/// order, those away included; else the connected player whose body it is; else
/// none [M6; rung 13].
pub const ENTITY_PLAYERS: &str = "patina.entity.players";
/// `() -> (ptr i32, len i32)`: `world.players`, the players in the run's world as a
/// list of players, in the order the engine lists them (`entity.players-in`), each
/// with its body when it has one [FL C01; ladder-on-base 2].
pub const WORLD_PLAYERS: &str = "patina.world.players";

/// `patina.data.find.<Struct>(id, len) -> (found, at)`: the record of a kind of
/// data whose id in a run is `id` (a root's is its entry's key, one directly in it
/// `<entry key>/<id>`), as eight-byte cells at `at`; found 0 when none is
/// [rung 13, spec 1.11].
pub const DATA_FIND: &str = "patina.data.find.";

/// [`DATA_FIND`] for struct `name`: its kind's entries read with
/// [`patina_ir::DATA_ALL`], and each record that could be it asked its id.
pub fn data_find_fn(prelude: &patina_sema::HostPrelude, name: &str) -> Result<Function, String> {
    use patina_ir::lower::{flat, list_stride};
    let sig = prelude
        .structs
        .iter()
        .find(|s| s.name == name)
        .ok_or_else(|| format!("no struct `{name}` to find"))?;
    let (k, field) = patina_sema::items::request_record(prelude, sig.ty)
        .ok_or_else(|| format!("`{name}` is found in no one kind of data"))?;
    let root = &prelude.structs[prelude.data_kinds[k].root as usize];
    // The cell a field starts at, among a struct's flat values.
    let cell = |s: &patina_sema::prelude::StructSig, f: usize| -> u32 {
        s.shape().fields[..f]
            .iter()
            .map(|(_, t)| flat(*t).len() as u32)
            .sum()
    };
    let id_field = sig
        .shape()
        .fields
        .iter()
        .position(|(n, _)| n == "id")
        .ok_or_else(|| format!("`{name}` has no id"))?;
    let id_at = 8 * cell(sig, id_field);
    let mut b = FnBuilder::new(
        format!("{DATA_FIND}{name}"),
        vec![ValTy::I32, ValTy::I32],
        vec![ValTy::I32, ValTy::I32],
    );
    let (ptr, len) = (b.param(0), b.param(1));
    let all = b.call_fn(
        &format!("{}{k}", patina_ir::DATA_ALL),
        vec![],
        &[ValTy::I32; 2],
    );
    // The record at `r`, when its id is the one sent.
    let ask = |b: &mut FnBuilder, r: Local| {
        let p = b.load(MemTy::I32, l(r), id_at);
        let n = b.load(MemTy::I32, l(r), id_at + 8);
        let same = b.call_fn(
            patina_ir::runtime::STR_EQ,
            vec![l(p), l(n), l(ptr), l(len)],
            &[ValTy::I32],
        )[0];
        b.if_(l(same), |b| b.ret(vec![i32c(1), l(r)]));
    };
    let rows =
        |b: &mut FnBuilder, at: Local, n: Local, stride: u32, f: &dyn Fn(&mut FnBuilder, Local)| {
            let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
            let row = b.set(ValTy::I32, Expr::Op(l(at)));
            b.loop_(|b| {
                let done = b.bin32(BinOp::GeS, l(i), l(n));
                b.emit(Inst::BrIf(l(done), 1));
                f(b, row);
                b.assign(
                    row,
                    Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride as i32)),
                );
                b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
                b.emit(Inst::Br(0));
            });
        };
    let in_root = field.map(|f| (8 * cell(root, f), root.shape().fields[f].1));
    rows(
        &mut b,
        all[0],
        all[1],
        list_stride(root.ty),
        &|b, row| match in_root {
            None => ask(b, row),
            Some((off, patina_sema::Ty::List(_))) => {
                let at = b.load(MemTy::I32, l(row), off);
                let n = b.load(MemTy::I32, l(row), off + 8);
                rows(b, at, n, list_stride(sig.ty), &|b, r| ask(b, r));
            }
            Some((off, _)) => {
                let r = b.bin32(BinOp::Add, l(row), i32c(off as i32));
                ask(b, r);
            }
        },
    );
    b.ret(vec![i32c(0), i32c(0)]);
    Ok(b.finish())
}

/// `(key, key_len, id, len) -> (id, len)`: a record's id in a run, its entry's
/// key and `/` before it (`game:harvest/first_seeds`); an id that has a `/`
/// already (a `ref` written in full) as it is [rung 13].
pub const FULL_ID: &str = "patina.data.full_id";

/// [`FULL_ID`].
pub fn full_id_fn() -> Function {
    let mut b = FnBuilder::new(FULL_ID, vec![ValTy::I32; 4], vec![ValTy::I32, ValTy::I32]);
    let (kp, kn, p, n) = (b.param(0), b.param(1), b.param(2), b.param(3));
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeS, l(i), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let at = b.bin32(BinOp::Add, l(p), l(i));
        let c = b.load(MemTy::U8, l(at), 0);
        let slash = b.bin32(BinOp::Eq, l(c), i32c(i32::from(b'/')));
        b.if_(l(slash), |b| b.ret(vec![l(p), l(n)]));
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        b.emit(Inst::Br(0));
    });
    let head = b.bin32(BinOp::Add, l(kn), i32c(1));
    let size = b.bin32(BinOp::Add, l(head), l(n));
    let buf = b.call_fn(
        patina_ir::runtime::ALLOC,
        vec![l(size), i32c(1)],
        &[ValTy::I32],
    )[0];
    b.emit(Inst::Copy {
        dst: l(buf),
        src: l(kp),
        len: l(kn),
    });
    let at = b.bin32(BinOp::Add, l(buf), l(kn));
    b.store(MemTy::U8, l(at), 0, i32c(i32::from(b'/')));
    let at = b.bin32(BinOp::Add, l(buf), l(head));
    b.emit(Inst::Copy {
        dst: l(at),
        src: l(p),
        len: l(n),
    });
    b.ret(vec![l(buf), l(size)]);
    b.finish()
}

/// A run's ids are full [rung 13]: in the record at `at` (a struct `sig`, eight
/// bytes a flat value), the `ref`s to records (not to a whole entry, whose key is
/// its id) and, below the entry's root, its own `id`, each through [`FULL_ID`]
/// with the entry's key; a root also does this to the records directly in it.
///
/// `plain`: a `text` field holds the words as written, made a message shown so in
/// every language; on an engine with `data_words` it is the engine's message
/// already, keyed as its writer's at load, and left as it is [data-text-keys E1].
fn full_ids(
    b: &mut FnBuilder,
    prelude: &patina_sema::HostPrelude,
    sig: &patina_sema::prelude::StructSig,
    at: Local,
    key: (Local, Local),
    root: bool,
    plain: bool,
) {
    use patina_sema::Ty;
    let flat = patina_ir::lower::flat;
    let roots: Vec<&str> = prelude
        .data_kinds
        .iter()
        .map(|k| prelude.structs[k.root as usize].name.as_str())
        .collect();
    let full = |b: &mut FnBuilder, cell: Local, off: u32| {
        let p = b.load(MemTy::I32, l(cell), off);
        let n = b.load(MemTy::I32, l(cell), off + 8);
        let made = b.call_fn(
            FULL_ID,
            vec![l(key.0), l(key.1), l(p), l(n)],
            &[ValTy::I32; 2],
        );
        b.store(MemTy::I32, l(cell), off, l(made[0]));
        b.store(MemTy::I32, l(cell), off + 8, l(made[1]));
    };
    let each = |b: &mut FnBuilder,
                list: Local,
                off: u32,
                stride: u32,
                f: &dyn Fn(&mut FnBuilder, Local)| {
        let rows = b.load(MemTy::I32, l(list), off);
        let n = b.load(MemTy::I32, l(list), off + 8);
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let row = b.set(ValTy::I32, Expr::Op(l(rows)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            f(b, row);
            b.assign(
                row,
                Expr::Bin(BinOp::Add, ValTy::I32, l(row), i32c(stride as i32)),
            );
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
    };
    let mut c = 0u32;
    for (i, (name, ty)) in sig.shape().fields.iter().enumerate() {
        let off = 8 * c;
        c += flat(*ty).len() as u32;
        let to_record = sig
            .refs
            .get(i)
            .cloned()
            .flatten()
            .is_some_and(|t| !roots.contains(&t.as_str()));
        match *ty {
            // Text in data: the words as written, a message shown so in every
            // language [C11; screens-text-1].
            Ty::Text if plain => {
                let p = b.load(MemTy::I32, l(at), off);
                let n = b.load(MemTy::I32, l(at), off + 8);
                let made = b.call_fn(patina_ir::text::PLAIN, vec![l(p), l(n)], &[ValTy::I32; 2]);
                b.store(MemTy::I32, l(at), off, l(made[0]));
                b.store(MemTy::I32, l(at), off + 8, l(made[1]));
            }
            Ty::Str if (name == "id" && !root) || to_record => full(b, at, off),
            Ty::List(item) if *item == Ty::Str && to_record => {
                each(b, at, off, 16, &|b, row| full(b, row, 0));
            }
            Ty::List(item) if root && matches!(*item, Ty::Struct(_)) => {
                let inner = *item;
                if let Some(rec) = prelude.structs.iter().find(|s| s.ty == inner) {
                    let stride = patina_ir::lower::list_stride(inner);
                    each(b, at, off, stride, &|b, row| {
                        full_ids(b, prelude, rec, row, key, false, plain)
                    });
                }
            }
            Ty::Struct(_) if root => {
                if let Some(rec) = prelude.structs.iter().find(|s| s.ty == *ty) {
                    let inner = b.bin32(BinOp::Add, l(at), i32c(off as i32));
                    full_ids(b, prelude, rec, inner, key, false, plain);
                }
            }
            _ => {}
        }
    }
}

/// The function a lowering of this module's is called by.
pub fn name_of(l: &Lowering) -> &'static str {
    match l {
        Lowering::Spawn => SPAWN,
        Lowering::PlacedPosition => PLACED_POSITION,
        Lowering::WorldCarrier => WORLD_CARRIER,
        Lowering::TeamOf => TEAM_OF,
        Lowering::TeamsOfKind => TEAMS_OF_KIND,
        Lowering::TeamJoin => TEAM_JOIN,
        Lowering::TeamCreate => TEAM_CREATE,
        Lowering::TeamLeave => TEAM_LEAVE,
        Lowering::TeamDisband => TEAM_DISBAND,
        Lowering::PlayerRealm => PLAYER_REALM,
        Lowering::EntityPlayers => ENTITY_PLAYERS,
        Lowering::WorldPlayers => WORLD_PLAYERS,
        Lowering::PathFollow => PATH_FOLLOW,
        Lowering::PathProgress => PATH_PROGRESS,
        Lowering::PathPause => PATH_PAUSE,
        Lowering::EntityPath => ENTITY_PATH,
        Lowering::PathPoints => PATH_POINTS,
        _ => "patina.host.world.none",
    }
}

impl Glue<'_> {
    /// [`RANDOM`]: `world-time.random` in this world (the save's own, as spawning
    /// and searching are), for the subject, at the site mixed with the run's
    /// count of draws, brought into the range: the low end plus what was drawn
    /// modulo the range's size, or what was drawn when the range is every `i64`.
    ///
    /// In a predicted run outside `server { }` (the handler's own code and every
    /// function it calls) the draw is the run's instead, the same on the
    /// presser's machine and the server: the call's seed (a hash of the world's
    /// prediction salt, the player, the input tick and the handler's slot, which
    /// the engine hands the run) mixed with the site and the run's own count of
    /// such draws, through SplitMix64's finaliser, in the module; no host is
    /// asked [P7]. A draw in `server { }` is the world's, as in server code, and
    /// counts apart, so the presser's machine, which skips the block, counts the
    /// run's draws as the server does.
    pub fn random_fn(&self, m: &mut Module) -> Result<Function, String> {
        let iface = format!("manifold:world/world-time@{}", self.resolved.version);
        let (callee, sig) = self.import(m, &iface, "random")?;
        let g = (*self.draws.borrow()).ok_or("a draw with no count of draws")?;
        let mut b = FnBuilder::new(
            RANDOM,
            vec![ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I64],
            vec![ValTy::I64],
        );
        let (site, lo, hi, subject) = (b.param(0), b.param(1), b.param(2), b.param(3));
        let r = b.set(ValTy::I64, Expr::Op(i64c(0)));
        let golden = || i64c(0x9E37_79B9_7F4A_7C15_u64 as i64);
        // A predicted run's own code: the run's state block is open and no
        // `server { }` block is.
        let s = b.set(ValTy::I32, Expr::Op(Operand::Global(self.pred_global)));
        let predicting = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.if_(l(s), |b| {
            let depth = b.load(MemTy::I32, l(s), crate::predicted::BLOCK_DEPTH);
            let none_open = b.un(UnOp::Eqz, ValTy::I32, l(depth));
            b.assign(predicting, Expr::Op(l(none_open)));
        });
        let mut failure = Ok(());
        b.if_else(
            l(predicting),
            |b| {
                let n = b.load(MemTy::I32, l(s), crate::predicted::DRAWS);
                let next = b.bin32(BinOp::Add, l(n), i32c(1));
                b.store(MemTy::I32, l(s), crate::predicted::DRAWS, l(next));
                let seed = b.load(MemTy::I64, l(s), crate::predicted::SEED);
                let wide = b.un(UnOp::ExtendU, ValTy::I32, l(next));
                let count = b.set(
                    ValTy::I64,
                    Expr::Bin(BinOp::Mul, ValTy::I64, l(wide), golden()),
                );
                let x = b.set(
                    ValTy::I64,
                    Expr::Bin(BinOp::Xor, ValTy::I64, l(seed), l(site)),
                );
                b.assign(x, Expr::Bin(BinOp::Add, ValTy::I64, l(x), l(count)));
                // SplitMix64's finaliser.
                for (shift, times) in [
                    (30, 0xBF58_476D_1CE4_E5B9_u64),
                    (27, 0x94D0_49BB_1331_11EB_u64),
                ] {
                    let shifted = b.set(
                        ValTy::I64,
                        Expr::Bin(BinOp::ShrU, ValTy::I64, l(x), i64c(shift)),
                    );
                    b.assign(x, Expr::Bin(BinOp::Xor, ValTy::I64, l(x), l(shifted)));
                    b.assign(
                        x,
                        Expr::Bin(BinOp::Mul, ValTy::I64, l(x), i64c(times as i64)),
                    );
                }
                let shifted = b.set(
                    ValTy::I64,
                    Expr::Bin(BinOp::ShrU, ValTy::I64, l(x), i64c(31)),
                );
                b.assign(r, Expr::Bin(BinOp::Xor, ValTy::I64, l(x), l(shifted)));
            },
            |b| {
                let n = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
                let next = b.bin32(BinOp::Add, l(n), i32c(1));
                b.emit(Inst::SetGlobal(g, l(next)));
                let wide = b.un(UnOp::ExtendU, ValTy::I32, l(n));
                let mixed = b.set(
                    ValTy::I64,
                    Expr::Bin(BinOp::Mul, ValTy::I64, l(wide), golden()),
                );
                let at = b.set(
                    ValTy::I64,
                    Expr::Bin(BinOp::Xor, ValTy::I64, l(site), l(mixed)),
                );
                let args = vec![i64c(0), i64c(0), l(subject), l(at)];
                if let Err(e) = self.checked(&sig, &args, b) {
                    failure = Err(e);
                    return;
                }
                let drawn = b.call(callee.clone(), args, &[ValTy::I64])[0];
                b.assign(r, Expr::Op(l(drawn)));
            },
        );
        failure?;
        let diff = b.set(ValTy::I64, Expr::Bin(BinOp::Sub, ValTy::I64, l(hi), l(lo)));
        let span = b.set(
            ValTy::I64,
            Expr::Bin(BinOp::Add, ValTy::I64, l(diff), i64c(1)),
        );
        let whole = b.un(UnOp::Eqz, ValTy::I64, l(span));
        let out = b.set(ValTy::I64, Expr::Op(l(r)));
        b.if_else(
            l(whole),
            |_| {},
            |b| {
                let k = b.set(
                    ValTy::I64,
                    Expr::Bin(BinOp::RemU, ValTy::I64, l(r), l(span)),
                );
                b.assign(out, Expr::Bin(BinOp::Add, ValTy::I64, l(lo), l(k)));
            },
        );
        b.ret(vec![l(out)]);
        Ok(b.finish())
    }

    /// [`STACK_MINT`]: `amounts.mint-stack` of the kind with no patch. None of it is
    /// a held value of its own (handle 0), as for amounts; a count below 0 or past
    /// what the engine counts fails the run in words.
    pub fn stack_mint_fn(&self, m: &mut Module) -> Result<Function, String> {
        let mut b = FnBuilder::new(
            STACK_MINT,
            vec![ValTy::I32, ValTy::I32, ValTy::I64, ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I64],
        );
        let (kind, kind_len, count) = (b.param(0), b.param(1), b.param(2));
        let none = b.un(UnOp::Eqz, ValTy::I64, l(count));
        b.if_(l(none), |b| {
            b.ret(vec![i32c(0), l(kind), l(kind_len), i64c(0)]);
        });
        let below = b.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I64, l(count), i64c(0)),
        );
        let past = b.set(
            ValTy::I32,
            Expr::Bin(BinOp::GtS, ValTy::I64, l(count), i64c(i64::from(u32::MAX))),
        );
        let wrong = b.bin32(BinOp::Or, l(below), l(past));
        let (words, words_len) =
            Self::text(m, "`ItemStack.mint` makes from 0 to 4,294,967,295 items");
        b.if_(l(wrong), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![words.clone(), words_len.clone()],
                &[],
            );
        });
        let small = b.un(UnOp::Wrap, ValTy::I64, l(count));
        // No patch: two empty lists.
        let patch = m.data(vec![0, 0]);
        let args = vec![
            l(kind),
            l(kind_len),
            l(small),
            Operand::Data(patch),
            i32c(2),
            l(b.param(3)),
            l(b.param(4)),
        ];
        let r = self.amount_call(
            m,
            &mut b,
            "mint-stack",
            args,
            crate::glue_ext::Gives::Held,
            false,
        )?;
        b.ret(vec![l(r[0]), l(kind), l(kind_len), l(count)]);
        Ok(b.finish())
    }

    /// [`LOOT_ROLL`]: `amounts.roll-loot` of the table at the call's place, and each
    /// stack it holds as a row of the list the loop walks: the held value, its
    /// kind's key and its count, eight bytes each [B7; blocks-1 E2]. A refusal fails
    /// the run in words: nothing was rolled.
    pub fn loot_roll_fn(&self, m: &mut Module) -> Result<Function, String> {
        let mut b = FnBuilder::new(
            LOOT_ROLL,
            vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32],
            vec![ValTy::I32, ValTy::I32],
        );
        let words = crate::glue_ext::CallWords {
            not_permitted: Some("the mod may not make items: its `uses` needs `item.give`"),
            unknown_kind: Some("this world has no such loot table"),
            other: Some("the loot table was not rolled"),
            ..Default::default()
        };
        let args = (0..4).map(|k| l(b.param(k))).collect();
        let r = self.amount_call_with(
            m,
            &mut b,
            "roll-loot",
            args,
            crate::glue_ext::Gives::List,
            false,
            &words,
        )?;
        let (held, n) = (r[0], r[1]);
        let amounts = self.amounts_if();
        let (kind_of, kind_sig) = self.import(m, &amounts, "held-kind")?;
        let kind_ret = self.types.result_of(&amounts, "held-kind")?;
        let (kind_po, _, _) = self.types.result_payload(&kind_ret)?;
        let size = b.bin32(BinOp::Mul, l(n), i32c(32));
        let size = b.bin32(BinOp::Add, l(size), i32c(8));
        let rows = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(size), i32c(8)],
            &[ValTy::I32],
        )[0];
        let kp = Self::alloc(&mut b, self.types.size(&kind_ret).max(16), 8);
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let mut done: Result<(), String> = Ok(());
        b.loop_(|b| {
            let end = b.bin32(BinOp::GeU, l(i), l(n));
            b.emit(Inst::BrIf(l(end), 1));
            let at = b.bin32(BinOp::Mul, l(i), i32c(4));
            let at = b.bin32(BinOp::Add, l(held), l(at));
            let h = b.load(MemTy::I32, l(at), 0);
            let row = b.bin32(BinOp::Mul, l(i), i32c(32));
            let row = b.bin32(BinOp::Add, l(rows), l(row));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            done = self.loot_row(m, b, h, row, kp, (&kind_of, &kind_sig, &kind_ret, kind_po));
            b.emit(Inst::Br(0));
        });
        done?;
        b.ret(vec![l(rows), l(n)]);
        Ok(b.finish())
    }

    /// One row of [`LOOT_ROLL`]'s list: held value `h`'s kind (`held-kind`, into
    /// `kp`) and count (`held-value`), each read failing the run in words.
    fn loot_row(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        h: Local,
        row: Local,
        kp: Local,
        kind: (
            &patina_ir::Callee,
            &patina_wasm::abi::CoreSig,
            &wit_parser::Type,
            u32,
        ),
    ) -> Result<(), String> {
        let (kind_of, kind_sig, kind_ret, kind_po) = kind;
        let args = vec![l(h), l(kp)];
        self.checked_read(kind_sig, &args, b)?;
        b.emit(Inst::Call {
            callee: kind_of.clone(),
            args,
            results: vec![],
        });
        self.refuse_unless_ok(b, m, kind_ret, kp, "a rolled stack's kind was not read")?;
        let k = b.load(MemTy::I32, l(kp), kind_po);
        let k_len = b.load(MemTy::I32, l(kp), kind_po + 4);
        let count = self.amount_call(
            m,
            b,
            "held-value",
            vec![l(h)],
            crate::glue_ext::Gives::Value,
            false,
        )?[0];
        b.store(MemTy::I32, l(row), 0, l(h));
        b.store(MemTy::I32, l(row), 8, l(k));
        b.store(MemTy::I32, l(row), 16, l(k_len));
        b.store(MemTy::I64, l(row), 24, l(count));
        Ok(())
    }

    /// The function behind one of this module's lowerings.
    pub fn world_fn(&self, m: &mut Module, l: &Lowering) -> Result<Function, String> {
        match l {
            Lowering::PlacedPosition => self.placed_position_fn(m),
            Lowering::WorldCarrier => self.world_carrier_fn(m),
            Lowering::TeamOf => self.team_of_fn(m),
            Lowering::TeamsOfKind => self.teams_of_kind_fn(m),
            Lowering::TeamJoin => self.team_join_fn(m),
            Lowering::TeamCreate => self.team_create_fn(m),
            Lowering::TeamLeave => self.team_leave_fn(m, false),
            Lowering::TeamDisband => self.team_leave_fn(m, true),
            Lowering::PlayerRealm => self.player_realm_fn(m),
            Lowering::EntityPlayers => self.entity_players_fn(m),
            Lowering::WorldPlayers => self.world_players_fn(m),
            Lowering::PathFollow => self.path_follow_fn(m, false),
            Lowering::PathProgress => self.path_progress_fn(m),
            Lowering::PathPause => self.path_pause_fn(m),
            Lowering::EntityPath => self.entity_path_fn(m),
            Lowering::PathPoints => self.path_points_fn(m),
            Lowering::Spawn => self.spawn_fn(m, false),
            other => Err(format!(
                "`{}` is not one of the world's functions",
                name_of(other)
            )),
        }
    }

    fn entity_iface(&self) -> String {
        format!("manifold:entity/entity@{}", self.resolved.version)
    }

    /// One player found directly (E13, [`crate::bindings::Resolved::player_lookup`]):
    /// `entity.<func>(args) -> result<option<player-entry>>`. Whether one was found,
    /// where their entry is, and where its fields are in it. A refused lookup fails
    /// the run, saying `what`.
    pub(crate) fn player_entry(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        func: &str,
        args: Vec<Operand>,
        what: &str,
    ) -> Result<(Local, Local, EntryAt), String> {
        let iface = self.entity_iface();
        let (callee, sig) = self.import(m, &iface, func)?;
        let ret = self.types.result_of(&iface, func)?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let (opt_po, entry) = self
            .types
            .option_payload(&ok.ok_or_else(|| format!("{func} gives nothing"))?)?;
        let at = self.entry_at(&entry)?;
        let rp = Self::alloc(b, self.types.size(&ret).max(16), 8);
        let mut args = args;
        args.push(l(rp));
        self.checked_read(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        self.refuse_read(b, m, &ret, rp, what)?;
        let found = b.load(MemTy::U8, l(rp), po);
        let e = b.bin32(BinOp::Add, l(rp), i32c((po + opt_po) as i32));
        Ok((found, e, at))
    }

    /// Where a `player-entry`'s fields are.
    pub(crate) fn entry_at(&self, entry: &wit_parser::Type) -> Result<EntryAt, String> {
        let (player_off, player_ref) = self.types.field(entry, "player")?;
        let (peer_off, _) = self.types.field(&player_ref, "peer")?;
        let (id_off, player_id) = self.types.field(&player_ref, "id")?;
        let (hi_off, _) = self.types.field(&player_id, "high")?;
        let (lo_off, _) = self.types.field(&player_id, "low")?;
        let (body_off, body) = self.types.field(entry, "body")?;
        let (body_po, entity_ref) = self.types.option_payload(&body)?;
        let (entity_off, _) = self.types.field(&entity_ref, "entity")?;
        let (eid_off, _) = self.types.field(&entity_ref, "id")?;
        Ok(EntryAt {
            peer: player_off + peer_off,
            high: player_off + id_off + hi_off,
            low: player_off + id_off + lo_off,
            has_body: body_off,
            body: body_off + body_po + entity_off,
            body_id: body_off + body_po + eid_off,
        })
    }

    fn brain_iface(&self) -> String {
        format!("manifold:entity/brain@{}", self.resolved.version)
    }

    /// An entity that a run has just spawned has its lasting id and no handle yet:
    /// what is asked of it here cannot be answered.
    fn refuse_pending(b: &mut FnBuilder, m: &mut Module, handle: Local) {
        let pending = b.bin64(BinOp::Eq, l(handle), i64c(0));
        let d = m.data(PENDING.as_bytes().to_vec());
        b.if_(l(pending), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(d), i32c(PENDING.len() as i32)],
                &[],
            );
        });
    }

    /// [`patina_ir::lower::task_rt::AGAIN`]: the entity a paused call kept, by its
    /// lasting id, found again for this run. One that is gone has the handle no
    /// entity has, so the first thing asked of it is refused as gone [T6].
    pub fn again_fn(&self, m: &mut Module) -> Result<Function, String> {
        use patina_ir::lower::task_rt;
        let entity = self.entity_iface();
        let (resolve, resolve_sig) = self.import(m, &entity, "resolve-id")?;
        let ret = self.types.result_of(&entity, "resolve-id")?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let (opt_po, _) = self
            .types
            .option_payload(&ok.ok_or("resolve-id gives nothing")?)?;
        let mut b = FnBuilder::new(task_rt::AGAIN, vec![ValTy::I64], vec![ValTy::I64]);
        let id = b.param(0);
        let unset = b.bin64(BinOp::Eq, l(id), i64c(0));
        b.if_(l(unset), |b| b.ret(vec![i64c(0)]));
        let rr = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(id), l(rr)];
        self.checked_read(&resolve_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: resolve,
            args,
            results: vec![],
        });
        self.refuse_read(&mut b, m, &ret, rr, "the entity could not be found again")?;
        let some = b.load(MemTy::U8, l(rr), po);
        let dead = b.un(UnOp::Eqz, ValTy::I32, l(some));
        b.if_(l(dead), |b| b.ret(vec![i64c(task_rt::GONE)]));
        let handle = b.load(MemTy::I64, l(rr), po + opt_po);
        b.ret(vec![l(handle)]);
        Ok(b.finish())
    }

    /// [`WORLD_PLAYERS`]: `entity.players-in` for the run's world, each entry a row of
    /// a list of players (peer, id's halves, body's handle, body's lasting id; the body
    /// 0 for a player without one).
    fn world_players_fn(&self, m: &mut Module) -> Result<Function, String> {
        let iface = self.entity_iface();
        let (players, players_sig) = self.import(m, &iface, "players-in")?;
        let pret = self.types.result_of(&iface, "players-in")?;
        let (ppo, pok, _) = self.types.result_payload(&pret)?;
        let entry = self
            .types
            .list_element(&pok.ok_or("players-in gives nothing")?)?;
        let entry_size = self.types.size(&entry) as i32;
        let at = self.entry_at(&entry)?;
        let row = patina_ir::lower::list_stride(self.player) as i32;

        let mut b = FnBuilder::new(WORLD_PLAYERS, vec![], vec![ValTy::I32, ValTy::I32]);
        let pp = Self::alloc(&mut b, self.types.size(&pret).max(4), 8);
        // The world the code's entity is in [O8; reach].
        let (hi, lo) = self.run_space(m, &mut b);
        let args = vec![l(hi), l(lo), l(pp)];
        self.checked_read(&players_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: players,
            args,
            results: vec![],
        });
        self.refuse_read(
            &mut b,
            m,
            &pret,
            pp,
            "the world's players could not be read",
        )?;
        let ptr = b.load(MemTy::I32, l(pp), ppo);
        let n = b.load(MemTy::I32, l(pp), ppo + 4);
        let bytes = b.bin32(BinOp::Mul, l(n), i32c(row));
        let out = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(bytes), i32c(8)],
            &[ValTy::I32],
        )[0];
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let k = b.bin32(BinOp::Mul, l(i), i32c(entry_size));
            let e = b.bin32(BinOp::Add, l(ptr), l(k));
            let k = b.bin32(BinOp::Mul, l(i), i32c(row));
            let r = b.bin32(BinOp::Add, l(out), l(k));
            // Its body, when it has one: else a body of 0, as a player away has.
            let (ent, eid) = body_of_entry(b, e, at);
            let vals = [
                b.load(MemTy::I64, l(e), at.peer),
                b.load(MemTy::I64, l(e), at.high),
                b.load(MemTy::I64, l(e), at.low),
                ent,
                eid,
            ];
            for (k, v) in vals.into_iter().enumerate() {
                b.store(MemTy::I64, l(r), 8 * k as u32, l(v));
            }
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        b.ret(vec![l(out), l(n)]);
        Ok(b.finish())
    }

    /// [`ENTITY_PLAYERS`]: `teams.members` of the entity's lasting id; when it is
    /// no team, `entity.players`' entry whose body it is.
    fn entity_players_fn(&self, m: &mut Module) -> Result<Function, String> {
        use patina_ir::lower::task_rt;
        let teams = format!("manifold:entity/teams@{}", self.resolved.version);
        let (members, members_sig) = self.import(m, &teams, "members")?;
        let mret = self.types.result_of(&teams, "members")?;
        let (mpo, mok, _) = self.types.result_payload(&mret)?;
        let pid = self
            .types
            .list_element(&mok.ok_or("members gives nothing")?)?;
        let pid_size = self.types.size(&pid) as i32;
        let (mhi, _) = self.types.field(&pid, "high")?;
        let (mlo, _) = self.types.field(&pid, "low")?;
        let iface = self.entity_iface();
        let pret = self.types.result_of(&iface, "players")?;
        let (ppo, pok, _) = self.types.result_payload(&pret)?;
        let entry = self
            .types
            .list_element(&pok.ok_or("players returns no list")?)?;
        let entry_size = self.types.size(&entry) as i32;
        let (player_off, player_ref) = self.types.field(&entry, "player")?;
        let (peer_off, _) = self.types.field(&player_ref, "peer")?;
        let (id_off, player_id) = self.types.field(&player_ref, "id")?;
        let (hi_off, _) = self.types.field(&player_id, "high")?;
        let (lo_off, _) = self.types.field(&player_id, "low")?;
        let (body_off, body) = self.types.field(&entry, "body")?;
        let (body_po, entity_ref) = self.types.option_payload(&body)?;
        let (entity_off, _) = self.types.field(&entity_ref, "entity")?;
        let (eid_off, _) = self.types.field(&entity_ref, "id")?;
        // A player in a list: peer, id's halves, body's handle, body's lasting id.
        let row = patina_ir::lower::list_stride(self.player) as i32;

        let mut b = FnBuilder::new(
            ENTITY_PLAYERS,
            vec![ValTy::I64, ValTy::I64],
            vec![ValTy::I32, ValTy::I32],
        );
        let id = b.param(1);
        let rp = Self::alloc(&mut b, self.types.size(&mret).max(16), 8);
        let args = vec![l(id), l(rp)];
        self.checked_read(&members_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: members,
            args,
            results: vec![],
        });
        // A team with members gives them. An entity that is no team (`gone`, E11;
        // a body too), or a team with none, gives what the body lookup below
        // gives: a body's player, or nobody. Any other error is a refusal.
        self.refuse_read_but(
            &mut b,
            m,
            &mret,
            rp,
            "the team's members could not be read",
            &["gone"],
        )?;
        let bad = b.load(MemTy::U8, l(rp), 0);
        let ok = b.un(UnOp::Eqz, ValTy::I32, l(bad));
        let count = b.load(MemTy::I32, l(rp), mpo + 4);
        let some = b.bin32(BinOp::GtS, l(count), i32c(0));
        let team = b.bin32(BinOp::And, l(ok), l(some));
        b.if_(l(team), |b| {
            let ptr = b.load(MemTy::I32, l(rp), mpo);
            let n = b.load(MemTy::I32, l(rp), mpo + 4);
            let bytes = b.bin32(BinOp::Mul, l(n), i32c(row));
            let out = b.call_fn(
                patina_ir::runtime::ALLOC,
                vec![l(bytes), i32c(8)],
                &[ValTy::I32],
            )[0];
            let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
            b.loop_(|b| {
                let done = b.bin32(BinOp::GeS, l(i), l(n));
                b.emit(Inst::BrIf(l(done), 1));
                let at = b.bin32(BinOp::Mul, l(i), i32c(pid_size));
                let e = b.bin32(BinOp::Add, l(ptr), l(at));
                let hi = b.load(MemTy::I64, l(e), mhi);
                let lo = b.load(MemTy::I64, l(e), mlo);
                let found = b.call_fn(task_rt::PLAYER_AGAIN, vec![l(hi), l(lo)], &[ValTy::I64; 3]);
                let at = b.bin32(BinOp::Mul, l(i), i32c(row));
                let r = b.bin32(BinOp::Add, l(out), l(at));
                for (k, v) in [found[0], hi, lo, found[1], found[2]]
                    .into_iter()
                    .enumerate()
                {
                    b.store(MemTy::I64, l(r), 8 * k as u32, l(v));
                }
                b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
                b.emit(Inst::Br(0));
            });
            b.ret(vec![l(out), l(n)]);
        });
        // No team: the connected player whose body it is, if any.
        if self.resolved.player_lookup {
            let handle = b.param(0);
            let (found, e, at) = self.player_entry(
                m,
                &mut b,
                "player-of",
                vec![l(handle)],
                "the entity's player could not be found",
            )?;
            b.if_(l(found), |b| {
                let out = b.call_fn(
                    patina_ir::runtime::ALLOC,
                    vec![i32c(row), i32c(8)],
                    &[ValTy::I32],
                )[0];
                let (ent, eid) = body_of_entry(b, e, at);
                let vals = [
                    b.load(MemTy::I64, l(e), at.peer),
                    b.load(MemTy::I64, l(e), at.high),
                    b.load(MemTy::I64, l(e), at.low),
                    ent,
                    eid,
                ];
                for (k, v) in vals.into_iter().enumerate() {
                    b.store(MemTy::I64, l(out), 8 * k as u32, l(v));
                }
                b.ret(vec![l(out), i32c(1)]);
            });
            b.ret(vec![i32c(0), i32c(0)]);
            return Ok(b.finish());
        }
        let (players, players_sig) = self.import(m, &iface, "players")?;
        let pp = Self::alloc(&mut b, self.types.size(&pret).max(4), 8);
        let args = vec![l(pp)];
        self.checked_read(&players_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: players,
            args,
            results: vec![],
        });
        self.refuse_read(&mut b, m, &pret, pp, "the players could not be read")?;
        let ptr = b.load(MemTy::I32, l(pp), ppo);
        let n = b.load(MemTy::I32, l(pp), ppo + 4);
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let at = b.bin32(BinOp::Mul, l(i), i32c(entry_size));
            let e = b.bin32(BinOp::Add, l(ptr), l(at));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            let has = b.load(MemTy::U8, l(e), body_off);
            let eid = b.load(MemTy::I64, l(e), body_off + body_po + eid_off);
            let same = b.bin64(BinOp::Eq, l(eid), l(id));
            let both = b.bin32(BinOp::And, l(has), l(same));
            b.if_(l(both), |b| {
                let out = b.call_fn(
                    patina_ir::runtime::ALLOC,
                    vec![i32c(row), i32c(8)],
                    &[ValTy::I32],
                )[0];
                let vals = [
                    b.load(MemTy::I64, l(e), player_off + peer_off),
                    b.load(MemTy::I64, l(e), player_off + id_off + hi_off),
                    b.load(MemTy::I64, l(e), player_off + id_off + lo_off),
                    b.load(MemTy::I64, l(e), body_off + body_po + entity_off),
                    eid,
                ];
                for (k, v) in vals.into_iter().enumerate() {
                    b.store(MemTy::I64, l(out), 8 * k as u32, l(v));
                }
                b.ret(vec![l(out), i32c(1)]);
            });
            b.emit(Inst::Br(0));
        });
        b.ret(vec![i32c(0), i32c(0)]);
        Ok(b.finish())
    }

    /// [`patina_ir::lower::task_rt::PLAYER_AGAIN`]: the player a paused call kept,
    /// by their id, as they are now: where they are connected, and their body. A
    /// peer and a body's handle are a session's; a player who left and came back,
    /// or whose world was saved and loaded, has others [T6].
    pub fn player_again_fn(&self, m: &mut Module) -> Result<Function, String> {
        use patina_ir::lower::task_rt;
        let iface = self.entity_iface();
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
        let (eid_off, _) = self.types.field(&entity_ref, "id")?;
        let mut b = FnBuilder::new(
            task_rt::PLAYER_AGAIN,
            vec![ValTy::I64, ValTy::I64],
            vec![ValTy::I64, ValTy::I64, ValTy::I64],
        );
        let (high, low) = (b.param(0), b.param(1));
        let left = vec![i64c(0), i64c(task_rt::GONE), i64c(0)];
        if self.resolved.player_lookup {
            let (found, e, at) = self.player_entry(
                m,
                &mut b,
                "player-by-id",
                vec![l(high), l(low)],
                "the player could not be found",
            )?;
            let none = b.un(UnOp::Eqz, ValTy::I32, l(found));
            let gone = left.clone();
            b.if_(l(none), |b| b.ret(gone));
            let peer = b.load(MemTy::I64, l(e), at.peer);
            let (ent, eid) = body_of_entry(&mut b, e, at);
            b.ret(vec![l(peer), l(ent), l(eid)]);
            return Ok(b.finish());
        }
        let (callee, sig) = self.import(m, &iface, "players")?;
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(4), 8);
        let args = vec![l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        self.refuse_read(&mut b, m, &ret, rp, "the players could not be read")?;
        let ptr = b.load(MemTy::I32, l(rp), po);
        let n = b.load(MemTy::I32, l(rp), po + 4);
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let at = b.bin32(BinOp::Mul, l(i), i32c(entry_size as i32));
            let e = b.bin32(BinOp::Add, l(ptr), l(at));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            let hi = b.load(MemTy::I64, l(e), player_off + id_off + hi_off);
            let lo = b.load(MemTy::I64, l(e), player_off + id_off + lo_off);
            let a = b.bin64(BinOp::Eq, l(hi), l(high));
            let c = b.bin64(BinOp::Eq, l(lo), l(low));
            let same = b.bin32(BinOp::And, l(a), l(c));
            b.if_(l(same), |b| {
                let peer = b.load(MemTy::I64, l(e), player_off + peer_off);
                let has = b.load(MemTy::U8, l(e), body_off);
                let ent = b.set(ValTy::I64, Expr::Op(i64c(0)));
                let eid = b.set(ValTy::I64, Expr::Op(i64c(0)));
                b.if_(l(has), |b| {
                    let x = b.load(MemTy::I64, l(e), body_off + body_po + entity_off);
                    let y = b.load(MemTy::I64, l(e), body_off + body_po + eid_off);
                    b.assign(ent, Expr::Op(l(x)));
                    b.assign(eid, Expr::Op(l(y)));
                });
                b.ret(vec![l(peer), l(ent), l(eid)]);
            });
            b.emit(Inst::Br(0));
        });
        b.ret(left);
        Ok(b.finish())
    }

    /// [`patina_ir::lower::task_rt::VAR_FOUND`] and
    /// [`patina_ir::lower::task_rt::VAR_KEPT`]: an entity a var holds, as the
    /// component's state is read from the engine and written back [T6].
    ///
    /// `synced`: a var the mod sends to players' machines names an entity. A
    /// player's machine is sent the entity as it knows it, a handle with no lasting
    /// id, which is then the entity [lang-core-2 stage 0]. A mod with none keeps the
    /// function without that test.
    pub fn var_entity_fns(&self, m: &mut Module, synced: bool) -> Result<Vec<Function>, String> {
        use patina_ir::lower::task_rt;
        let entity = self.entity_iface();
        let time = format!("manifold:world/world-time@{}", self.resolved.version);
        let (resolve, resolve_sig) = self.import(m, &entity, "resolve-id")?;
        let (tick, _) = self.import(m, &time, "tick")?;
        let ret = self.types.result_of(&entity, "resolve-id")?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let (opt_po, _) = self
            .types
            .option_payload(&ok.ok_or("resolve-id gives nothing")?)?;
        // The mark of an entity spawned in tick `t`: never a handle (those are
        // not negative), never 0 or the handle of nothing.
        let mark = |b: &mut FnBuilder| {
            let now = b.call(tick.clone(), vec![], &[ValTy::I64])[0];
            b.bin64(BinOp::Sub, i64c(-2), l(now))
        };

        let mut b = FnBuilder::new(
            task_rt::VAR_FOUND,
            vec![ValTy::I64, ValTy::I64],
            vec![ValTy::I64],
        );
        let (stored, id) = (b.param(0), b.param(1));
        let unset = b.bin64(BinOp::Eq, l(id), i64c(0));
        if synced {
            // No lasting id and a handle (never a mark, which is below zero): the
            // entity as a player's machine knows it.
            let handle = b.bin64(BinOp::GtS, l(stored), i64c(0));
            let local = b.bin32(BinOp::And, l(unset), l(handle));
            b.if_(l(local), |b| b.ret(vec![l(stored)]));
        }
        b.if_(l(unset), |b| b.ret(vec![i64c(task_rt::GONE)]));
        let rr = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(id), l(rr)];
        self.checked_read(&resolve_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: resolve,
            args,
            results: vec![],
        });
        // Nobody to ask (a player's machine): the handle it was sent.
        let bad = b.load(MemTy::U8, l(rr), 0);
        b.if_(l(bad), |b| b.ret(vec![l(stored)]));
        let some = b.load(MemTy::U8, l(rr), po);
        b.if_(l(some), |b| {
            let handle = b.load(MemTy::I64, l(rr), po + opt_po);
            b.ret(vec![l(handle)]);
        });
        // Not in the world: spawned this tick and still to come, or gone.
        let this_tick = mark(&mut b);
        let pending = b.bin64(BinOp::Eq, l(stored), l(this_tick));
        b.if_(l(pending), |b| b.ret(vec![i64c(0)]));
        b.ret(vec![i64c(task_rt::GONE)]);
        let found = b.finish();

        let mut b = FnBuilder::new(task_rt::VAR_KEPT, vec![ValTy::I64], vec![ValTy::I64]);
        let handle = b.param(0);
        let known = b.bin64(BinOp::Ne, l(handle), i64c(0));
        b.if_(l(known), |b| b.ret(vec![l(handle)]));
        let this_tick = mark(&mut b);
        b.ret(vec![l(this_tick)]);
        Ok(vec![found, b.finish()])
    }

    /// [`PLACED_POSITION`]: where the placed thing a setting points at is. A
    /// setting nobody picked a thing for, or whose thing is gone, fails the run
    /// [M1].
    fn placed_position_fn(&self, m: &mut Module) -> Result<Function, String> {
        let entity = self.entity_iface();
        let (resolve, resolve_sig) = self.import(m, &entity, "resolve-id")?;
        let ret = self.types.result_of(&entity, "resolve-id")?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let (opt_po, _) = self
            .types
            .option_payload(&ok.ok_or("resolve-id gives nothing")?)?;
        if m.function(crate::calling::POSITION).is_none() {
            let f = self.position_fn(m)?;
            m.functions.push(f);
        }
        let mut b = FnBuilder::new(
            PLACED_POSITION,
            vec![ValTy::I64],
            vec![ValTy::F64, ValTy::F64, ValTy::F64],
        );
        let id = b.param(0);
        let unset = b.bin64(BinOp::Eq, l(id), i64c(0));
        let why = "the setting isn't set: pick its placed thing in the viewport";
        let d = m.data(why.as_bytes().to_vec());
        b.if_(l(unset), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(d), i32c(why.len() as i32)],
                &[],
            );
        });
        let rr = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(id), l(rr)];
        self.checked_read(&resolve_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: resolve,
            args,
            results: vec![],
        });
        let bad = b.load(MemTy::U8, l(rr), 0);
        let some = b.load(MemTy::U8, l(rr), po);
        let fine = b.un(UnOp::Eqz, ValTy::I32, l(bad));
        let live = b.bin32(BinOp::And, l(fine), l(some));
        let dead = b.un(UnOp::Eqz, ValTy::I32, l(live));
        let why = "the setting's placed thing is gone";
        let d = m.data(why.as_bytes().to_vec());
        b.if_(l(dead), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(d), i32c(why.len() as i32)],
                &[],
            );
        });
        let handle = b.load(MemTy::I64, l(rr), po + opt_po);
        let at = b.call_fn(
            crate::calling::POSITION,
            vec![l(handle)],
            &[ValTy::F64, ValTy::F64, ValTy::F64],
        );
        b.ret(at.into_iter().map(l).collect());
        Ok(b.finish())
    }

    /// [`TEAM_OF`]: `teams.team-of` for the player's lasting id and the kind's key.
    fn team_of_fn(&self, m: &mut Module) -> Result<Function, String> {
        let teams = format!("manifold:entity/teams@{}", self.resolved.version);
        let (callee, sig) = self.import(m, &teams, "team-of")?;
        let ret = self.types.result_of(&teams, "team-of")?;
        let (po, _) = self.types.option_payload(&ret)?;
        let mut b = FnBuilder::new(
            TEAM_OF,
            vec![
                ValTy::I64,
                ValTy::I64,
                ValTy::I64,
                ValTy::I64,
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
            ],
            vec![ValTy::I64],
        );
        let (hi, lo, key, len) = (b.param(1), b.param(2), b.param(5), b.param(6));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(hi), l(lo), l(key), l(len), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        let has = b.load(MemTy::U8, l(rp), 0);
        let none = b.un(UnOp::Eqz, ValTy::I32, l(has));
        b.if_(l(none), |b| b.ret(vec![i64c(0)]));
        let id = b.load(MemTy::I64, l(rp), po);
        b.ret(vec![l(id)]);
        Ok(b.finish())
    }

    /// [`TEAMS_OF_KIND`]: `teams.teams-of-kind`, its ids copied into a list of
    /// `Team`s (eight bytes each) [M6; client-team].
    fn teams_of_kind_fn(&self, m: &mut Module) -> Result<Function, String> {
        let teams = format!("manifold:entity/teams@{}", self.resolved.version);
        let (callee, sig) = self.import(m, &teams, "teams-of-kind")?;
        let ret = self.types.result_of(&teams, "teams-of-kind")?;
        let mut b = FnBuilder::new(
            TEAMS_OF_KIND,
            vec![
                ValTy::I64,
                ValTy::I64,
                ValTy::I64,
                ValTy::I64,
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
            ],
            vec![ValTy::I32, ValTy::I32],
        );
        let (hi, lo, key, len) = (b.param(1), b.param(2), b.param(5), b.param(6));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(hi), l(lo), l(key), l(len), l(rp)];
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
            let at = b.bin32(BinOp::Mul, l(i), i32c(8));
            let from = b.bin32(BinOp::Add, l(ptr), l(at));
            let to = b.bin32(BinOp::Add, l(out), l(at));
            let id = b.load(MemTy::I64, l(from), 0);
            b.store(MemTy::I64, l(to), 0, l(id));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        b.ret(vec![l(out), l(n)]);
        Ok(b.finish())
    }

    /// [`TEAM_JOIN`]: `teams.join`, drafted. A team that is gone, and a join the
    /// commit would refuse (the engine's `other` codes, [`JOIN_REFUSALS`]), are the
    /// script's `TeamError`; any other refusal fails the run [M6; client-team].
    fn team_join_fn(&self, m: &mut Module) -> Result<Function, String> {
        let teams = format!("manifold:entity/teams@{}", self.resolved.version);
        let (callee, sig) = self.import(m, &teams, "join")?;
        let ret = self.types.result_of(&teams, "join")?;
        let (po, _, err) = self.types.result_payload(&ret)?;
        let err = err.ok_or("`teams.join` gives no error")?;
        let gone = self.types.case(&err, "gone")?;
        let other = self.types.case(&err, "other")?;
        let words_at = po + self.types.variant_payload(&err)?;
        let codes: Vec<(Operand, i32, i32)> = JOIN_REFUSALS
            .iter()
            .map(|(code, k)| (Self::text(m, code).0, code.len() as i32, *k))
            .collect();
        let mut b = FnBuilder::new(TEAM_JOIN, vec![ValTy::I64; 6], vec![ValTy::I32]);
        let (team, hi, lo) = (b.param(0), b.param(2), b.param(3));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(team), l(hi), l(lo), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        let failed = b.load(MemTy::U8, l(rp), 0);
        b.if_(l(failed), |b| {
            let case = b.load(MemTy::U8, l(rp), po);
            let is_gone = b.bin32(BinOp::Eq, l(case), i32c(gone as i32));
            b.if_(l(is_gone), |b| b.ret(vec![i32c(0)]));
            let is_other = b.bin32(BinOp::Eq, l(case), i32c(other as i32));
            b.if_(l(is_other), |b| {
                let p = b.load(MemTy::I32, l(rp), words_at);
                let n = b.load(MemTy::I32, l(rp), words_at + 4);
                for (d, len, k) in &codes {
                    let same = b.call_fn(
                        patina_ir::runtime::STR_EQ,
                        vec![l(p), l(n), d.clone(), i32c(*len)],
                        &[ValTy::I32],
                    )[0];
                    b.if_(l(same), |b| b.ret(vec![i32c(*k)]));
                }
            });
        });
        self.refuse_unless_ok(&mut b, m, &ret, rp, "the player didn't join the team")?;
        b.ret(vec![i32c(-1)]);
        Ok(b.finish())
    }

    /// [`TEAM_CREATE`]: `teams.create-team` of one kind, in the realm of the player
    /// named, if one is (`world-spaces.realm-of-player`): the new team's lasting id,
    /// status -1. A create the engine refuses fails the run [base-lib-4, E14].
    fn team_create_fn(&self, m: &mut Module) -> Result<Function, String> {
        let v = &self.resolved.version;
        let teams = format!("manifold:entity/teams@{v}");
        let (callee, sig) = self.import(m, &teams, "create-team")?;
        let ret = self.types.result_of(&teams, "create-team")?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let spaces = format!("manifold:world/world-spaces@{v}");
        let (realm_of, realm_sig) = self.import(m, &spaces, "realm-of-player")?;
        let rret = self.types.result_of(&spaces, "realm-of-player")?;
        let (rpo, _) = self.types.option_payload(&rret)?;
        let mut b = FnBuilder::new(
            TEAM_CREATE,
            vec![
                ValTy::I32,
                ValTy::I32,
                ValTy::I32,
                ValTy::I64,
                ValTy::I64,
                ValTy::I64,
                ValTy::I64,
                ValTy::I64,
            ],
            vec![ValTy::I32, ValTy::I64],
        );
        let (kp, kl, has_player, peer) = (b.param(0), b.param(1), b.param(2), b.param(3));
        // The kinds: a list of one string, its (pointer, length).
        let list = Self::alloc(&mut b, 8, 4);
        b.store(MemTy::I32, l(list), 0, l(kp));
        b.store(MemTy::I32, l(list), 4, l(kl));
        // The realm: the player's, when one is named and is in one.
        let rtag = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let rptr = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let rlen = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let rrp = Self::alloc(&mut b, self.types.size(&rret).max(16), 8);
        let realm_args = vec![l(peer), l(rrp)];
        self.checked_read(&realm_sig, &realm_args, &b)?;
        b.if_(l(has_player), |b| {
            b.emit(Inst::Call {
                callee: realm_of,
                args: realm_args.clone(),
                results: vec![],
            });
            let tag = b.load(MemTy::U8, l(rrp), 0);
            b.assign(rtag, Expr::Op(l(tag)));
            let p = b.load(MemTy::I32, l(rrp), rpo);
            let n = b.load(MemTy::I32, l(rrp), rpo + 4);
            b.assign(rptr, Expr::Op(l(p)));
            b.assign(rlen, Expr::Op(l(n)));
        });
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(list), i32c(1), l(rtag), l(rptr), l(rlen), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &ret, rp, "the team wasn't created")?;
        let team = b.load(MemTy::I64, l(rp), po);
        b.ret(vec![i32c(-1), l(team)]);
        Ok(b.finish())
    }

    /// [`TEAM_LEAVE`] (`disband` false) or [`TEAM_DISBAND`]: `teams.leave` or
    /// `teams.disband`, drafted. A team that is gone already is nothing to do; any
    /// other refusal fails the run [M6; client-team].
    fn team_leave_fn(&self, m: &mut Module, disband: bool) -> Result<Function, String> {
        let teams = format!("manifold:entity/teams@{}", self.resolved.version);
        let func = if disband { "disband" } else { "leave" };
        let (callee, sig) = self.import(m, &teams, func)?;
        let ret = self.types.result_of(&teams, func)?;
        let (name, params) = match disband {
            true => (TEAM_DISBAND, vec![ValTy::I64]),
            false => (TEAM_LEAVE, vec![ValTy::I64; 6]),
        };
        let mut b = FnBuilder::new(name, params, vec![]);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let mut args = vec![l(b.param(0))];
        if !disband {
            args.extend([l(b.param(2)), l(b.param(3))]);
        }
        args.push(l(rp));
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee,
            args,
            results: vec![],
        });
        let what = match disband {
            true => "the team wasn't disbanded",
            false => "the player didn't leave the team",
        };
        self.refuse_read_but(&mut b, m, &ret, rp, what, &["gone"])?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// The host's data functions, or why there are none.
    fn data_fns(&self) -> Result<&crate::bindings::DataFns, String> {
        self.resolved.data_kinds.as_ref().ok_or_else(|| {
            "this engine loads no kinds of data: its host description has no `Data` members or no `data_kinds` feature (a mod with `pub data` needs an engine with them)".to_string()
        })
    }

    /// [`patina_ir::DATA_REVISION`] for kind `k`: `data-kinds.revision(registry)`
    /// [rung 13].
    pub fn data_revision_fn(
        &self,
        m: &mut Module,
        k: usize,
        registry: &str,
    ) -> Result<Function, String> {
        let (iface, func) = self.data_fns()?.revision.clone();
        let (revision, sig) = self.import(m, &iface, &func)?;
        let mut b = FnBuilder::new(
            format!("{}{k}", patina_ir::DATA_REVISION),
            vec![],
            vec![ValTy::I64],
        );
        let d = m.data(registry.as_bytes().to_vec());
        let args = vec![Operand::Data(d), i32c(registry.len() as i32)];
        self.checked_read(&sig, &args, &b)?;
        let r = b.call(revision, args, &[ValTy::I64])[0];
        b.ret(vec![l(r)]);
        Ok(b.finish())
    }

    /// [`patina_ir::DATA_ALL`] for kind `k`: `data-kinds.entries(registry)`, each
    /// entry's canonical bytes decoded as its root into a list's items (eight bytes
    /// a flat value), its `id` field the entry's key, and the ids of the records
    /// directly in it, and its `ref`s, made full ([`full_ids`]). A kind the engine
    /// doesn't load fails the run in words [Q2; rung 13].
    ///
    /// `kept`: the module keeps the decoded entries between runs (criterion 4's
    /// C06): while the kind's `revision` is the one they were decoded at, they are
    /// given again without asking the engine; else they are decoded into memory the
    /// runs' heaps go around ([`patina_ir::runtime::Kept`]), with the revision, in
    /// `cell` (the revision, the rows, their count, and whether they are kept).
    /// Module memory survives between successful runs, and the engine's revision
    /// changes whenever the kind's entries or schema do.
    pub fn data_all_fn(
        &self,
        m: &mut Module,
        k: usize,
        registry: &str,
        prelude: &patina_sema::HostPrelude,
        kept: Option<(patina_ir::runtime::Kept, patina_ir::DataId, u32)>,
    ) -> Result<Function, String> {
        let root = &prelude.structs[prelude.data_kinds[k].root as usize];
        let (iface, func) = self.data_fns()?.entries.clone();
        let (entries, sig) = self.import(m, &iface, &func)?;
        let ret = self.types.result_of(&iface, &func)?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let list = ok.ok_or("entries gives nothing")?;
        let entry = self.types.list_element(&list)?;
        let entry_size = self.types.size(&entry);
        let (key_off, _) = self.types.field(&entry, "key")?;
        let (bytes_off, _) = self.types.field(&entry, "bytes")?;
        let stride = patina_ir::lower::list_stride(root.ty);

        let mut b = FnBuilder::new(
            format!("{}{k}", patina_ir::DATA_ALL),
            vec![],
            vec![ValTy::I32, ValTy::I32],
        );
        // Kept: given again while the revision holds; else the old ones dropped and
        // where these start noted.
        let start = kept.map(|(heap, cell, o)| {
            let cell = Operand::Data(cell);
            let rev = b.call_fn(
                &format!("{}{k}", patina_ir::DATA_REVISION),
                vec![],
                &[ValTy::I64],
            )[0];
            let was = b.load(MemTy::I64, cell.clone(), o);
            let same = b.bin64(BinOp::Eq, l(was), l(rev));
            let held = b.load(MemTy::I32, cell.clone(), o + 16);
            let hit = b.bin32(BinOp::And, l(same), l(held));
            b.if_(l(hit), |b| {
                let rows = b.load(MemTy::I32, cell.clone(), o + 8);
                let n = b.load(MemTy::I32, cell.clone(), o + 12);
                b.ret(vec![l(rows), l(n)]);
            });
            b.store(MemTy::I32, cell.clone(), o + 16, i32c(0));
            b.emit(Inst::SetGlobal(heap.lo, i32c(0)));
            b.emit(Inst::SetGlobal(heap.hi, i32c(0)));
            let pages = b.set(ValTy::I32, Expr::MemorySize);
            let end = b.bin32(BinOp::Shl, l(pages), i32c(16));
            b.emit(Inst::SetGlobal(heap.limit, l(end)));
            let at = b.set(ValTy::I32, Expr::Op(Operand::Global(patina_ir::HEAP)));
            (heap, cell, o, rev, at)
        });
        let d = m.data(registry.as_bytes().to_vec());
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![Operand::Data(d), i32c(registry.len() as i32), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: entries,
            args,
            results: vec![],
        });
        let failed = b.load(MemTy::U8, l(rp), 0);
        let why = format!("the mod's data `{registry}` can't be read here");
        let wd = m.data(why.as_bytes().to_vec());
        b.if_(l(failed), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(wd), i32c(why.len() as i32)],
                &[],
            );
        });
        let ptr = b.load(MemTy::I32, l(rp), po);
        let n = b.load(MemTy::I32, l(rp), po + 4);
        let size = b.bin32(BinOp::Mul, l(n), i32c(stride as i32));
        let base = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(size), i32c(8)],
            &[ValTy::I32],
        )[0];
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let fields = root.shape().fields.clone();
        // Kept, its trait values are decoded now too, once a revision
        // [trait-values-in-data].
        let traits = if kept.is_some() {
            patina_link::codec::TraitValues::Decoded
        } else {
            patina_link::codec::TraitValues::Bytes
        };
        // The engine's bytes of the entries: a time is its text [R8-5].
        let _wire = patina_link::codec::data_time::data_wire();
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let at = b.bin32(BinOp::Mul, l(i), i32c(entry_size as i32));
            let e = b.bin32(BinOp::Add, l(ptr), l(at));
            let at_item = b.bin32(BinOp::Mul, l(i), i32c(stride as i32));
            let item = b.bin32(BinOp::Add, l(base), l(at_item));
            let p = b.load(MemTy::I32, l(e), bytes_off);
            let mut kc = 0u32;
            for (name, ty) in &fields {
                if name == "id" && *ty == patina_sema::Ty::Str {
                    // The entry's key: not in its bytes.
                    let kp = b.load(MemTy::I32, l(e), key_off);
                    let kn = b.load(MemTy::I32, l(e), key_off + 4);
                    b.store(MemTy::I32, l(item), 8 * kc, l(kp));
                    b.store(MemTy::I32, l(item), 8 * (kc + 1), l(kn));
                    kc += 2;
                } else {
                    patina_link::codec::decode_cells_as(b, *ty, p, item, 0, &mut kc, traits);
                }
            }
            let kp = b.load(MemTy::I32, l(e), key_off);
            let kn = b.load(MemTy::I32, l(e), key_off + 4);
            full_ids(
                b,
                prelude,
                root,
                item,
                (kp, kn),
                true,
                !crate::decls::data_words(self.bundle),
            );
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            b.emit(Inst::Br(0));
        });
        // Kept, at a revision the engine gave (0 is none): everything this decode
        // allocated, the engine's answer with it, until the revision moves.
        if let Some((heap, cell, o, rev, at)) = start {
            let some = b.bin64(BinOp::Ne, l(rev), patina_ir::build::i64c(0));
            b.if_(l(some), |b| {
                b.emit(Inst::SetGlobal(heap.lo, l(at)));
                b.emit(Inst::SetGlobal(heap.hi, Operand::Global(patina_ir::HEAP)));
                b.store(MemTy::I64, cell.clone(), o, l(rev));
                b.store(MemTy::I32, cell.clone(), o + 8, l(base));
                b.store(MemTy::I32, cell.clone(), o + 12, l(n));
                b.store(MemTy::I32, cell.clone(), o + 16, i32c(1));
            });
        }
        b.ret(vec![l(base), l(n)]);
        Ok(b.finish())
    }

    /// [`CARRIER_ID`], added to the module once.
    pub(crate) fn carrier_id_fn(&self, m: &mut Module) -> Result<(), String> {
        if m.function(CARRIER_ID).is_some() {
            return Ok(());
        }
        let entity = self.entity_iface();
        let (ref_of, ref_sig) = self.import(m, &entity, "ref-of")?;
        let ret = self.types.result_of(&entity, "ref-of")?;
        let (rpo, rok, _) = self.types.result_payload(&ret)?;
        let (ropt_po, eref) = self
            .types
            .option_payload(&rok.ok_or("ref-of gives nothing")?)?;
        let (rid_off, _) = self.types.field(&eref, "id")?;
        let mut b = FnBuilder::new(CARRIER_ID, vec![ValTy::I64], vec![ValTy::I64]);
        let handle = b.param(0);
        let rr = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(handle), l(rr)];
        self.checked_read(&ref_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: ref_of,
            args,
            results: vec![],
        });
        self.refuse_read(
            &mut b,
            m,
            &ret,
            rr,
            "the carrier's lasting id could not be read",
        )?;
        let some = b.load(MemTy::U8, l(rr), rpo);
        let gone = b.un(UnOp::Eqz, ValTy::I32, l(some));
        let (wp, wl) = Self::text(m, "the realm's or world's carrier is gone");
        b.if_(l(gone), |b| {
            b.call_fn(crate::glue_ext::FAIL_HERE, vec![wp, wl], &[]);
        });
        let id = b.load(MemTy::I64, l(rr), rpo + ropt_po + rid_off);
        b.ret(vec![l(id)]);
        m.functions.push(b.finish());
        Ok(())
    }

    /// [`PLAYER_REALM`]: `realm-of-player`, then that realm's `scope-carrier` and
    /// its lasting id. A player in no realm (gone), or a realm with no carrier,
    /// fails the run in words.
    fn player_realm_fn(&self, m: &mut Module) -> Result<Function, String> {
        let spaces = format!("manifold:world/world-spaces@{}", self.resolved.version);
        let (of, of_sig) = self.import(m, &spaces, "realm-of-player")?;
        let of_ret = self.types.result_of(&spaces, "realm-of-player")?;
        let (opo, _) = self.types.option_payload(&of_ret)?;
        let (carrier, carrier_sig) = self.import(m, &spaces, "scope-carrier")?;
        let scope = self.types.param_of(&spaces, "scope-carrier", "scope")?;
        let realm_case = self.types.case(&scope, "realm")?;
        let scope_flat = self.types.flat(&scope)?;
        let carrier_ret = self.types.result_of(&spaces, "scope-carrier")?;
        let (cpo, _) = self.types.option_payload(&carrier_ret)?;
        self.carrier_id_fn(m)?;

        let mut b = FnBuilder::new(
            PLAYER_REALM,
            vec![ValTy::I64; 5],
            vec![ValTy::I64, ValTy::I64],
        );
        let peer = b.param(0);
        let fail = |b: &mut FnBuilder, m: &mut Module, why: &str| {
            let d = m.data(why.as_bytes().to_vec());
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(d), i32c(why.len() as i32)],
                &[],
            );
        };
        let or = Self::alloc(&mut b, self.types.size(&of_ret).max(16), 8);
        let args = vec![l(peer), l(or)];
        self.checked_read(&of_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: of,
            args,
            results: vec![],
        });
        let has = b.load(MemTy::U8, l(or), 0);
        let none = b.un(UnOp::Eqz, ValTy::I32, l(has));
        b.if_(l(none), |b| {
            fail(b, m, "the player is in no realm: they have left")
        });
        let ptr = b.load(MemTy::I32, l(or), opo);
        let len = b.load(MemTy::I32, l(or), opo + 4);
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
            fail(b, m, "the player's realm has no components of its own")
        });
        let handle = b.load(MemTy::I64, l(cr), cpo);
        let id = b.call_fn(CARRIER_ID, vec![l(handle)], &[ValTy::I64])[0];
        b.ret(vec![l(handle), l(id)]);
        Ok(b.finish())
    }

    /// [`WORLD_CARRIER`]: the entity the world's own components are on, and its
    /// lasting id. "This world" is the one the code's entity is in [O8; reach].
    pub(crate) fn world_carrier_fn(&self, m: &mut Module) -> Result<Function, String> {
        let spaces = format!("manifold:world/world-spaces@{}", self.resolved.version);
        let (carrier, carrier_sig) = self.import(m, &spaces, "scope-carrier")?;
        let scope = self.types.param_of(&spaces, "scope-carrier", "scope")?;
        let world_case = self.types.case(&scope, "world")?;
        let scope_flat = self.types.flat(&scope)?;
        let carrier_ret = self.types.result_of(&spaces, "scope-carrier")?;
        let (cpo, _) = self.types.option_payload(&carrier_ret)?;
        self.carrier_id_fn(m)?;

        let mut b = FnBuilder::new(WORLD_CARRIER, vec![], vec![ValTy::I64, ValTy::I64]);
        let cr = Self::alloc(&mut b, self.types.size(&carrier_ret).max(16), 8);
        // The world the code's entity is in [O8; reach].
        let (hi, lo) = self.run_space(m, &mut b);
        let mut args = fill(vec![i32c(world_case as i32), l(hi), l(lo)], &scope_flat);
        args.push(l(cr));
        self.checked_read(&carrier_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: carrier,
            args,
            results: vec![],
        });
        let has = b.load(MemTy::U8, l(cr), 0);
        let none = b.un(UnOp::Eqz, ValTy::I32, l(has));
        let why = "this world has no components of its own";
        let d = m.data(why.as_bytes().to_vec());
        b.if_(l(none), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(d), i32c(why.len() as i32)],
                &[],
            );
        });
        let handle = b.load(MemTy::I64, l(cr), cpo);
        let id = b.call_fn(CARRIER_ID, vec![l(handle)], &[ValTy::I64])[0];
        b.ret(vec![l(handle), l(id)]);
        Ok(b.finish())
    }

    /// [`PATH_FOLLOW`]: `brain.follow-path` at the follower's own speed (0, which
    /// the engine reads as "keep the speed it has"); with `at`, [`PATH_FOLLOW_AT`]:
    /// at the speed given, in metres a second, or 0 when none is. A mod has the ones
    /// it calls, so one that never names a speed is as it was before speeds. A path
    /// that was never picked fails the run; so does the engine's refusal.
    pub(crate) fn path_follow_fn(&self, m: &mut Module, at: bool) -> Result<Function, String> {
        let brain = self.brain_iface();
        let (follow, sig) = self.import(m, &brain, "follow-path")?;
        let ret = self.types.result_of(&brain, "follow-path")?;
        let mut params = vec![ValTy::I64, ValTy::I64, ValTy::I64];
        if at {
            params.extend([ValTy::I32, ValTy::F64]);
        }
        let name = if at { PATH_FOLLOW_AT } else { PATH_FOLLOW };
        let mut b = FnBuilder::new(name, params, vec![]);
        let (handle, path) = (b.param(0), b.param(2));
        let speed = if at {
            let speed = b.set(ValTy::F64, Expr::Op(Operand::F64(0f64.to_bits())));
            let given = b.param(4);
            let has = b.param(3);
            b.if_(l(has), |b| b.assign(speed, Expr::Op(l(given))));
            l(b.un(UnOp::F64ToF32, ValTy::F64, l(speed)))
        } else {
            Operand::F32(0f32.to_bits())
        };
        Self::refuse_pending(&mut b, m, handle);
        let unset = b.bin64(BinOp::Eq, l(path), i64c(0));
        let why = "the path isn't set: pick its placed thing in the viewport";
        let d = m.data(why.as_bytes().to_vec());
        b.if_(l(unset), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(d), i32c(why.len() as i32)],
                &[],
            );
        });
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(handle), l(path), speed, l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: follow,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &ret, rp, "the path was not followed")?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`PATH_PAUSE`]: `brain.pause-path` [tier 1]: the follower stops where it
    /// stands and keeps its place, which `follow` of the same path goes on from. The
    /// engine's refusal fails the run.
    ///
    /// An engine whose `host.json` has no `Brain.pause_path` gives a mod no way to
    /// pause a follower: a mod that pauses one isn't built against it.
    fn path_pause_fn(&self, m: &mut Module) -> Result<Function, String> {
        if self
            .bundle
            .description
            .member("Brain", "pause_path")
            .is_err()
        {
            return Err(
                "this engine gives a mod no way to pause a path follower (`Brain.pause_path`): `follower.pause()` isn't built against it"
                    .into(),
            );
        }
        let brain = self.brain_iface();
        let (pause, sig) = self.import(m, &brain, "pause-path")?;
        let ret = self.types.result_of(&brain, "pause-path")?;
        let mut b = FnBuilder::new(PATH_PAUSE, vec![ValTy::I64, ValTy::I64], vec![]);
        let handle = b.param(0);
        Self::refuse_pending(&mut b, m, handle);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(handle), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: pause,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &ret, rp, "the follower was not paused")?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// [`PATH_PROGRESS`]: `brain.path-progress`, 0 for an entity that follows
    /// nothing.
    fn path_progress_fn(&self, m: &mut Module) -> Result<Function, String> {
        let brain = self.brain_iface();
        let (progress, sig) = self.import(m, &brain, "path-progress")?;
        let ret = self.types.result_of(&brain, "path-progress")?;
        let (po, _) = self.types.option_payload(&ret)?;
        let mut b = FnBuilder::new(
            PATH_PROGRESS,
            vec![ValTy::I64, ValTy::I64],
            vec![ValTy::F64],
        );
        let handle = b.param(0);
        Self::refuse_pending(&mut b, m, handle);
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(8), 4);
        let args = vec![l(handle), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: progress,
            args,
            results: vec![],
        });
        let out = b.set(ValTy::F64, Expr::Op(Operand::F64(0f64.to_bits())));
        let has = b.load(MemTy::U8, l(rp), 0);
        b.if_(l(has), |b| {
            let bits = b.load(MemTy::I32, l(rp), po);
            b.assign(out, Expr::Un(UnOp::F32BitsToF64, ValTy::I32, l(bits)));
        });
        b.ret(vec![l(out)]);
        Ok(b.finish())
    }

    /// [`ENTITY_PATH`]: the entity as a path [tier 1]. A path is its entity's
    /// lasting id ([`PATH_FOLLOW`] hands it to `brain.follow-path`), so this asks
    /// the engine one thing: whether the entity carries [`PATH_COMPONENT`]. That is
    /// `entity.offering-on` by the one component type, which reads the one entity
    /// and searches nothing; its row names the entity's lasting id, which is the
    /// path. No row (it carries none, or is gone), or a carrier the engine keeps no
    /// lasting id for (nothing could follow it), is 0, the `none` of `Path?`.
    ///
    /// An entity spawned in this run has no handle to ask by: the run fails as it
    /// does for anything else asked of one ([`PENDING`]).
    fn entity_path_fn(&self, m: &mut Module) -> Result<Function, String> {
        if self.bundle.description.features.get("offering_on") != Some(&true) {
            return Err(
                "this engine can't ask one entity what it carries (`offering_on`, crossmod-1 E6): `entity.path` isn't built against it"
                    .into(),
            );
        }
        let iface = self.entity_iface();
        let (offering_on, sig) = self.import(m, &iface, "offering-on")?;
        let ret = self.types.result_of(&iface, "offering-on")?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let which = self.types.param_of(&iface, "offering-on", "which")?;
        let by_components = self.types.case(&which, "components")?;
        let mut b = FnBuilder::new(ENTITY_PATH, vec![ValTy::I64, ValTy::I64], vec![ValTy::I64]);
        let handle = b.param(0);
        Self::refuse_pending(&mut b, m, handle);
        // components(list): the one type id, where it is and how many.
        let ty = crate::decls::type_id(PATH_COMPONENT).to_le_bytes().to_vec();
        let types = b.un(UnOp::ExtendU, ValTy::I32, Operand::Data(m.data(ty)));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![
            l(handle),
            i32c(by_components as i32),
            l(types),
            i64c(1),
            l(rp),
        ];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: offering_on,
            args,
            results: vec![],
        });
        self.refuse_read(&mut b, m, &ret, rp, "asking whether an entity is a path")?;
        let rows = b.load(MemTy::I32, l(rp), po);
        let n = b.load(MemTy::I32, l(rp), po + 4);
        let none = b.un(UnOp::Eqz, ValTy::I32, l(n));
        b.if_(l(none), |b| b.ret(vec![i64c(0)]));
        // `offer-ref { entity, id, component }`: the id is the path.
        let id = b.load(MemTy::I64, l(rows), 8);
        b.ret(vec![l(id)]);
        Ok(b.finish())
    }

    /// [`PATH_POINTS`]: where a path goes [tier 1]: `brain.path-points` of the
    /// path's lasting id, its `dvec3`s copied into a list of `Vec3`s (three floats,
    /// 24 bytes, as the engine's are). The engine gives them as places in the world
    /// (each point of the path's data plus where the path's entity is), in order.
    ///
    /// A path that was never picked fails the run, as [`PATH_FOLLOW`]'s does; so
    /// does the engine's refusal (`other("not-a-path")`: no such entity, or one that
    /// is no path a follower could follow), in the engine's words.
    ///
    /// An engine whose `host.json` has no `Brain.path_points` gives a mod no way to
    /// a path's points: a mod that asks for them isn't built against it.
    fn path_points_fn(&self, m: &mut Module) -> Result<Function, String> {
        if self
            .bundle
            .description
            .member("Brain", "path_points")
            .is_err()
        {
            return Err(
                "this engine gives a mod no way to a path's points (`Brain.path_points`): `path.points` isn't built against it"
                    .into(),
            );
        }
        let brain = self.brain_iface();
        let (points, sig) = self.import(m, &brain, "path-points")?;
        let ret = self.types.result_of(&brain, "path-points")?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let point = self
            .types
            .list_element(&ok.ok_or("`brain.path-points` gives nothing")?)?;
        if self.types.size(&point) != 24 {
            return Err(format!(
                "the host's `brain.path-points` gives points of {} bytes; this compiler reads three floats, 24 (update the Manifold backend)",
                self.types.size(&point)
            ));
        }
        let mut b = FnBuilder::new(PATH_POINTS, vec![ValTy::I64], vec![ValTy::I32, ValTy::I32]);
        let path = b.param(0);
        let unset = b.bin64(BinOp::Eq, l(path), i64c(0));
        let why = "the path isn't set: pick its placed thing in the viewport";
        let d = m.data(why.as_bytes().to_vec());
        b.if_(l(unset), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(d), i32c(why.len() as i32)],
                &[],
            );
        });
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![l(path), l(rp)];
        self.checked_read(&sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: points,
            args,
            results: vec![],
        });
        self.refuse_read(&mut b, m, &ret, rp, "reading where a path goes")?;
        let from = b.load(MemTy::I32, l(rp), po);
        let n = b.load(MemTy::I32, l(rp), po + 4);
        let bytes = b.bin32(BinOp::Mul, l(n), i32c(24));
        let out = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(bytes), i32c(8)],
            &[ValTy::I32],
        )[0];
        // Float by float: three to a point.
        let at = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(at), l(bytes));
            b.emit(Inst::BrIf(l(done), 1));
            let src = b.bin32(BinOp::Add, l(from), l(at));
            let dst = b.bin32(BinOp::Add, l(out), l(at));
            let v = b.load(MemTy::F64, l(src), 0);
            b.store(MemTy::F64, l(dst), 0, l(v));
            b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(at), i32c(8)));
            b.emit(Inst::Br(0));
        });
        b.ret(vec![l(out), l(n)]);
        Ok(b.finish())
    }

    /// [`SPAWN`]: one of a prefab at a place [T1]. A lasting id is reserved for it
    /// (`entity.reserve-ids`), and the spawn is an op under that id, checked now and
    /// made when the run succeeds, as a despawn is. The entity is its lasting id
    /// with no handle until it exists, the tick after.
    ///
    /// `owned` is [`SPAWN_OWNED`]: the op names the player who owns the entity (the
    /// engine's own owner of an entity, set at its spawn). The plain one names no
    /// owner, and the engine makes the entity the mod's.
    pub(crate) fn spawn_fn(&self, m: &mut Module, owned: bool) -> Result<Function, String> {
        self.spawn_body(m, owned, None)
    }

    /// The spawn of `world.spawn(…, with: [C(…), …])` for `with`'s components, each
    /// its frame, its index and the mask of its vars given: the owned spawn's
    /// values, then each given var's, component by component [TIER-2 D6; reach;
    /// the owner's decision 7, 2026-12-04].
    pub(crate) fn spawn_with_fn(
        &self,
        m: &mut Module,
        with: &[(&crate::glue::Frame<'_>, usize, u64)],
    ) -> Result<Function, String> {
        self.spawn_body(m, true, Some(with))
    }

    fn spawn_body(
        &self,
        m: &mut Module,
        owned: bool,
        with: Option<&[(&crate::glue::Frame<'_>, usize, u64)]>,
    ) -> Result<Function, String> {
        let entity = self.entity_iface();
        let (reserve, reserve_sig) = self.import(m, &entity, "reserve-ids")?;
        let reserve_ret = self.types.result_of(&entity, "reserve-ids")?;
        let (reserve_po, _, _) = self.types.result_payload(&reserve_ret)?;
        let (archetype, archetype_sig) = self.import(m, &entity, "archetype-id")?;
        let archetype_ret = self.types.result_of(&entity, "archetype-id")?;
        let (apo, aok, _) = self.types.result_payload(&archetype_ret)?;
        let (aopt_po, _) = self
            .types
            .option_payload(&aok.ok_or("archetype-id gives nothing")?)?;
        let spawn_as = match with {
            Some(_) => {
                self.bundle
                    .schemas
                    .variant("EntityOp", "SpawnWith")
                    .map_err(|_| {
                        "this engine spawns no thing with its first values (`EntityOp::SpawnWith`): `with:` isn't built against it".to_string()
                    })?
                    .index
            }
            None => self.bundle.schemas.variant("EntityOp", "SpawnAs")?.index,
        };
        let mut params = vec![ValTy::I32, ValTy::I32, ValTy::F64, ValTy::F64, ValTy::F64];
        let by_player = match owned {
            true => {
                params.push(ValTy::I32);
                params.extend([ValTy::I64; 5]);
                Some(self.bundle.schemas.variant("Owner", "Player")?.index)
            }
            false => None,
        };
        // The given vars' values, each var's flat values in turn, component by
        // component.
        let components: &[(&crate::glue::Frame<'_>, usize, u64)] = with.unwrap_or(&[]);
        let given: Vec<Vec<usize>> = components
            .iter()
            .map(|(fr, _, mask)| {
                (0..fr.component.vars.len().min(64))
                    .filter(|i| mask & (1u64 << i) != 0)
                    .collect()
            })
            .collect();
        for ((fr, _, _), given) in components.iter().zip(&given) {
            for &i in given {
                params.extend(patina_ir::lower::flat(fr.layout.var(i).ty));
            }
        }
        let name = match with {
            Some(with) => spawn_with_name(
                &with
                    .iter()
                    .map(|(_, ci, mask)| (*ci as i64, *mask as i64))
                    .collect::<Vec<_>>(),
            ),
            None if owned => SPAWN_OWNED.to_string(),
            None => SPAWN.to_string(),
        };
        let mut b = FnBuilder::new(&name, params, vec![ValTy::I64, ValTy::I64]);
        let (key, len) = (b.param(0), b.param(1));
        // Which archetype the key names in this world.
        let ar = Self::alloc(&mut b, self.types.size(&archetype_ret).max(16), 8);
        let args = vec![l(key), l(len), l(ar)];
        self.checked_read(&archetype_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: archetype,
            args,
            results: vec![],
        });
        let bad = b.load(MemTy::U8, l(ar), 0);
        let some = b.load(MemTy::U8, l(ar), apo);
        let fine = b.un(UnOp::Eqz, ValTy::I32, l(bad));
        let known = b.bin32(BinOp::And, l(fine), l(some));
        let unknown = b.un(UnOp::Eqz, ValTy::I32, l(known));
        let why = "this world has no such prefab";
        let d = m.data(why.as_bytes().to_vec());
        b.if_(l(unknown), |b| {
            b.call_fn(
                crate::glue_ext::FAIL_HERE,
                vec![Operand::Data(d), i32c(why.len() as i32)],
                &[],
            );
        });
        let dense = b.load(MemTy::I32, l(ar), apo + aopt_po);
        // A lasting id for it.
        let rr = Self::alloc(&mut b, self.types.size(&reserve_ret).max(16), 8);
        let args = vec![i32c(1), l(rr)];
        self.checked_read(&reserve_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: reserve,
            args,
            results: vec![],
        });
        self.refuse_unless_ok(&mut b, m, &reserve_ret, rr, "the entity was not spawned")?;
        let ids = b.load(MemTy::I32, l(rr), reserve_po);
        let id = b.load(MemTy::I64, l(ids), 0);
        // With `with:`, each component's parts as the thing starts: a frame at the
        // declared values, the given vars over them, each part encoded as a run
        // writes it back. Its settings are the prefab's data.
        let mut starts: Vec<PartStart> = Vec::new();
        let extra = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let mut k = 11;
        for ((fr, _, _), given) in components.iter().zip(&given) {
            let frame = b.call_fn(
                patina_link::frames::NEW,
                vec![i32c(fr.layout.size.max(8) as i32)],
                &[ValTy::I32],
            )[0];
            let text = self.text_form();
            for (i, var) in fr.component.vars.iter().enumerate() {
                patina_link::start::store(
                    &mut b,
                    m,
                    frame,
                    fr.layout.var(i).offset,
                    var.ty,
                    &var.init,
                    text.as_ref(),
                )?;
            }
            for &i in given {
                let slot = fr.layout.var(i);
                let flats = patina_ir::lower::flat(slot.ty);
                let vals: Vec<Local> = (k..k + flats.len()).map(|j| b.param(j)).collect();
                k += flats.len();
                use patina_ir::frame::{SLOT, Stored, stored};
                match stored(slot.ty) {
                    Stored::I64 => b.store(MemTy::I64, l(frame), slot.offset, l(vals[0])),
                    Stored::F64 => b.store(MemTy::F64, l(frame), slot.offset, l(vals[0])),
                    Stored::I32 => b.store(MemTy::I32, l(frame), slot.offset, l(vals[0])),
                    Stored::Bytes => {
                        for (j, v) in vals.iter().enumerate() {
                            b.store(MemTy::I32, l(frame), slot.offset + 4 * j as u32, l(*v));
                        }
                    }
                    Stored::Cells(_) => {
                        for (j, (t, v)) in flats.iter().zip(&vals).enumerate() {
                            let ty = match t {
                                ValTy::I32 => MemTy::I32,
                                ValTy::I64 => MemTy::I64,
                                _ => MemTy::F64,
                            };
                            b.store(ty, l(frame), slot.offset + SLOT * j as u32, l(*v));
                        }
                    }
                }
            }
            for part in fr.parts.iter().filter(|p| !p.settings) {
                let key = part.key(self.key_ns).into_bytes();
                // Its key and two lengths of five bytes at most.
                let fixed = key.len() as i32 + 10;
                b.assign(
                    extra,
                    Expr::Bin(BinOp::Add, ValTy::I32, l(extra), i32c(fixed)),
                );
                let enc = if part.vars.is_empty() {
                    None
                } else {
                    let enc = b.call_fn(
                        &crate::glue::encode_name(self.key_ns, part),
                        vec![l(frame)],
                        &[ValTy::I32, ValTy::I32],
                    );
                    b.assign(
                        extra,
                        Expr::Bin(BinOp::Add, ValTy::I32, l(extra), l(enc[1])),
                    );
                    Some((enc[0], enc[1]))
                };
                starts.push((key, enc));
            }
        }
        // The engine takes at most 64 starting values a spawn, one a part.
        if starts.len() > 64 {
            return Err(format!(
                "`with:` starts {} parts of components, and a spawn takes at most 64: give fewer components and set the rest on a later tick",
                starts.len()
            ));
        }
        // `[u32 len] SpawnAs { stable, spawn: SpawnArchetype { space, position, yaw,
        // archetype, variant, owner } }`, as postcard: the space's sixteen bytes
        // (the world the code's entity is in [O8; reach]: each half most
        // significant byte first, as the engine has a world's id), three floats, a
        // float of four bytes, a varint, and
        // two absences; or, for the second, an owner: `Some(Owner::Player(id))`,
        // the id's sixteen bytes as the engine has them (its two halves, the high
        // one first, each most significant byte first).
        let buf = match with {
            None => Self::alloc(&mut b, 120, 4),
            // The starting values' keys and bytes after it, and their count.
            Some(_) => {
                let size = b.bin32(BinOp::Add, l(extra), i32c(120 + 5));
                b.call_fn(
                    patina_ir::runtime::ALLOC,
                    vec![l(size), i32c(4)],
                    &[ValTy::I32],
                )[0]
            }
        };
        let p = b.bin32(BinOp::Add, l(buf), i32c(4));
        for v in [i64c(i64::from(spawn_as)), l(id)] {
            let next = b.call_fn(
                patina_link::codec::VARINT_WRITE,
                vec![l(p), v],
                &[ValTy::I32],
            )[0];
            b.assign(p, Expr::Op(l(next)));
        }
        let (space_hi, space_lo) = self.run_space(m, &mut b);
        store_id(&mut b, p, 0, space_hi, space_lo);
        for (k, c) in [b.param(2), b.param(3), b.param(4)].into_iter().enumerate() {
            b.store(MemTy::F64, l(p), 16 + 8 * k as u32, l(c));
        }
        b.store(MemTy::I32, l(p), 40, i32c(0));
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(44)));
        let wide = b.un(UnOp::ExtendU, ValTy::I32, l(dense));
        let next = b.call_fn(
            patina_link::codec::VARINT_WRITE,
            vec![l(p), l(wide)],
            &[ValTy::I32],
        )[0];
        b.assign(p, Expr::Op(l(next)));
        // No variant, and no owner: two absences. (The plain spawn's code is
        // what it was before a spawn could name an owner.)
        b.store(MemTy::U8, l(p), 0, i32c(0));
        b.store(MemTy::U8, l(p), 1, i32c(0));
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(2)));
        // Or the owner, when one is named: written over the second absence.
        if let Some(player) = by_player {
            let (there, high, low) = (b.param(5), b.param(7), b.param(8));
            b.if_(l(there), |b| {
                let at = b.bin32(BinOp::Sub, l(p), i32c(1));
                b.store(MemTy::U8, l(at), 0, i32c(1));
                b.store(MemTy::U8, l(at), 1, i32c(player as i32));
                store_id(b, at, 2, high, low);
                b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(17)));
            });
        }
        // `set: Vec<StartValue { component, bytes }>`: each part's key, then its
        // bytes, each after its length [TIER-2 D6].
        if with.is_some() {
            let count = i64c(starts.len() as i64);
            let next = b.call_fn(
                patina_link::codec::VARINT_WRITE,
                vec![l(p), count],
                &[ValTy::I32],
            )[0];
            b.assign(p, Expr::Op(l(next)));
            for (key, enc) in &starts {
                let n = key.len() as i32;
                let d = m.data(key.clone());
                let next = b.call_fn(
                    patina_link::codec::VARINT_WRITE,
                    vec![l(p), i64c(i64::from(n))],
                    &[ValTy::I32],
                )[0];
                b.assign(p, Expr::Op(l(next)));
                b.emit(Inst::Copy {
                    dst: l(p),
                    src: Operand::Data(d),
                    len: i32c(n),
                });
                b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(n)));
                match enc {
                    Some((ptr, len)) => {
                        let wide = b.un(UnOp::ExtendU, ValTy::I32, l(*len));
                        let next = b.call_fn(
                            patina_link::codec::VARINT_WRITE,
                            vec![l(p), l(wide)],
                            &[ValTy::I32],
                        )[0];
                        b.assign(p, Expr::Op(l(next)));
                        b.emit(Inst::Copy {
                            dst: l(p),
                            src: l(*ptr),
                            len: l(*len),
                        });
                        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(*len)));
                    }
                    None => {
                        b.store(MemTy::U8, l(p), 0, i32c(0));
                        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
                    }
                }
            }
        }
        let total = b.bin32(BinOp::Sub, l(p), l(buf));
        let body = b.bin32(BinOp::Sub, l(total), i32c(4));
        b.store(MemTy::I32, l(buf), 0, l(body));
        b.call_fn(crate::glue_ext::SUBMIT_CHECKED, vec![l(buf), l(total)], &[]);
        b.ret(vec![i64c(0), l(id)]);
        Ok(b.finish())
    }
}

/// An id's sixteen bytes at `at + from`: `hi`, then `lo`, each most significant byte
/// first, as the engine has a world's and a player's id; written by a loop, not
/// sixteen stores.
fn store_id(b: &mut FnBuilder, at: Local, from: u32, hi: Local, lo: Local) {
    let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let v = b.set(ValTy::I64, Expr::Op(l(hi)));
    b.loop_(|b| {
        // Byte `i` is `v >> (56 - 8 * (i % 8))`; `lo` from the ninth.
        let k = b.bin32(BinOp::And, l(i), i32c(7));
        let k8 = b.bin32(BinOp::Shl, l(k), i32c(3));
        let shift = b.bin32(BinOp::Sub, i32c(56), l(k8));
        let wide = b.un(UnOp::ExtendU, ValTy::I32, l(shift));
        let down = b.bin64(BinOp::ShrU, l(v), l(wide));
        let byte = b.un(UnOp::Wrap, ValTy::I64, l(down));
        let to = b.bin32(BinOp::Add, l(at), l(i));
        b.store(MemTy::U8, l(to), from, l(byte));
        b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
        let half = b.bin32(BinOp::Eq, l(i), i32c(8));
        b.if_(l(half), |b| b.assign(v, Expr::Op(l(lo))));
        let more = b.bin32(BinOp::LtU, l(i), i32c(16));
        b.emit(Inst::BrIf(l(more), 0));
    });
}

/// Where a `player-entry`'s fields are, from its start: the player's peer and
/// lasting id's halves, whether they have a body, and its handle and lasting id.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EntryAt {
    pub peer: u32,
    pub high: u32,
    pub low: u32,
    pub has_body: u32,
    pub body: u32,
    pub body_id: u32,
}

/// A found player's body from their entry at `e`: its handle and lasting id, or
/// (0, 0) when they have none.
pub(crate) fn body_of_entry(b: &mut FnBuilder, e: Local, at: EntryAt) -> (Local, Local) {
    let has = b.load(MemTy::U8, l(e), at.has_body);
    let ent = b.set(ValTy::I64, Expr::Op(i64c(0)));
    let eid = b.set(ValTy::I64, Expr::Op(i64c(0)));
    b.if_(l(has), |b| {
        let x = b.load(MemTy::I64, l(e), at.body);
        let y = b.load(MemTy::I64, l(e), at.body_id);
        b.assign(ent, Expr::Op(l(x)));
        b.assign(eid, Expr::Op(l(y)));
    });
    (ent, eid)
}
