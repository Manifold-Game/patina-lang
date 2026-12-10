//! Paused calls that wait for an event on a generic host: `wait opened` (its own
//! unit's), `wait door.opened` (a unit its carrier also carries), `wait knock` (one
//! the host fires, `surface.events`), and an event arm of `wait first`.
//!
//! A pause lists the keys of the events it waits for ([`task_rt::ON_EVENT`]: the
//! FNV-1a hash of the event's raise name, [`patina_sema::raise_name`] or
//! [`patina_sema::host_event_name`]). When the task is kept, its record keeps the
//! list and where the run's event queue ended when it paused. When a run hears an
//! event someone waits for ([`super::super::events`]), it hands the event's values,
//! as wire bytes ([`crate::wire`]), to [`DELIVER`]: each kept task that waits for
//! its key, that paused before the event was raised and that no event woke yet, is
//! woken by it: due at the next resume, where the wait takes it
//! ([`task_rt::TAKE_EVENT`]) and reads its values with the event's decoder
//! ([`task_rt::EVENT_TAKE`]). A task wakes for one event a resume: a second one it
//! waits for, raised before it ran, is not seen.
//!
//! An event's key is kept less its top bit: a key with it is an answer's, which a
//! paused call waits for the same way ([`super::signals`]).
//!
//! **Another carrier's event** (`wait d.Door.opened`, `d` another node), on a host
//! that keeps instances and carries answers between runs (`guest.tasks.signals`):
//! the pause waits for a signal instead, on [`patina_ir::carrier_event_key`] of the
//! carrier's handle and the event's key, which the host is told it listens for as it
//! is told an answer's. The run on that carrier whose unit raises the event sends its
//! values on that key ([`super::super::events`]), for each event the mod's code waits
//! for on another carrier (the link reads which from the code: a wait about an entity
//! that isn't the run's own). On any other host such a wait is refused where it is
//! written ([`patina_sema::limits::Lack::CarrierEventWaits`]), and a key alone says
//! which event.
//!
//! **Another mod's event** (`wait belt.carried`, `wait d.Door.opened` of a
//! dependency's unit), on a host that carries events between mods and answers: the
//! pause waits for the signal on [`patina_ir::carrier_event_key`] of the carrier the
//! event is about (the run's own for a need's event, the entity's for one on an
//! entity value; on a host of singletons, its one carrier, 0) and the event's key,
//! the hash of the name it crosses between mods under. The raising mod's run sends
//! every event it tells other mods on that key ([`super::super::events`]).
//!
//! A task record's fields for it (after the fields [`super`] lists):
//!
//! | Offset | Value |
//! |---|---|
//! | 48 | the keys it waits for (`i64` each) |
//! | 52 | how many |
//! | 56 | the key of the event that woke it (`i64`), 0 for none |
//! | 64 | that event's values: where, and how many bytes |
//! | 72 | the queue's length when it paused: events from there on are after its wait |
//!
//! In a mod that waits for an event the task runtime's state block
//! ([`crate::tasks`]) has more after its 56 bytes: the event a resume came of (its
//! key at 56, its values' bytes at 64 and 68), how many events the pause waits for
//! (72), and their keys from 80, eight bytes each, at most [`MOST`].

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::lower::task_rt;
use patina_ir::{
    BinOp, Expr, Function, GlobalId, Inst, Local, MemTy, Module, Operand, ValTy, runtime,
};

use super::Paused;

/// A record's keys the task waits for, and how many.
pub(super) const WAITS: u32 = 48;
pub(super) const WAIT_N: u32 = 52;
/// The key of the event that woke the task, 0 for none, and that event's bytes.
pub(super) const WOKE_KEY: u32 = 56;
pub(super) const WOKE_PTR: u32 = 64;
pub(super) const WOKE_LEN: u32 = 68;
/// The queue's length when the task paused.
const WAIT_FROM: u32 = 72;

/// The state block's event this resume came of: its key and its bytes.
const S_WOKE_KEY: u32 = 56;
const S_WOKE_PTR: u32 = 64;
const S_WOKE_LEN: u32 = 68;
/// How many events the pause waits for, and their keys.
pub(super) const S_EVENTS: u32 = 72;
const S_KEYS: i32 = 80;
/// The most events one pause waits for.
const MOST: i32 = 16;
/// The state block's size in a mod that waits for an event.
pub(super) const STATE_WITH_EVENTS: i32 = S_KEYS + 8 * MOST;

/// `patina.generic.tasks.deliver(key, at, bytes, len)`: the event of `key`, raised
/// at byte `at` of the run's queue with its values' bytes, woke each task that
/// waits for it.
pub(in crate::generic) const DELIVER: &str = "patina.generic.tasks.deliver";

/// What a pause is told when it waits for more events than it can.
const TOO_MANY: &[u8] = b"a paused call waits for more than 16 events";

fn st(b: &mut FnBuilder, g: GlobalId) -> Local {
    b.set(ValTy::I32, Expr::Op(Operand::Global(g)))
}

/// The events a pause waits for on a signal rather than in its own run's queue
/// (the module docs), by the key it is given.
pub(super) struct Across<'k> {
    /// The mod's own units' events it waits for on another carrier: none on a host
    /// that wakes no such wait.
    pub carriers: &'k [i64],
    /// The dependencies' events it waits for: none on a host that carries none.
    pub mods: &'k [i64],
    /// The host keeps instances: a carrier is named by its handle.
    pub by_handle: bool,
}

/// The task runtime's entries for event waits: `on_event`, `take_event` and
/// `events_clear` ([`task_rt`]), over the state block at `state`. `across` says
/// which events a pause waits for on a signal (the module docs).
pub(super) fn runtime(m: &mut Module, state: GlobalId, across: &Across<'_>) -> Vec<Function> {
    let why = m.data(TOO_MANY.to_vec());
    // on_event(entity, key): one more key, or the run fails.
    let mut b = FnBuilder::new(task_rt::ON_EVENT, vec![ValTy::I64, ValTy::I64], vec![]);
    let (entity, given) = (b.param(0), b.param(1));
    let key = signal_or_own(&mut b, across, entity, given);
    push_key(&mut b, state, why, key);
    b.ret(vec![]);
    let on = b.finish();

    // take_event(key, id) -> (taken, ptr, len): about the entity of that id, or 0
    // for the run's own carrier and the host's events.
    let mut b = FnBuilder::new(
        task_rt::TAKE_EVENT,
        vec![ValTy::I64, ValTy::I64],
        vec![ValTy::I32, ValTy::I32, ValTy::I32],
    );
    let (given, entity) = (b.param(0), b.param(1));
    let key = signal_or_own(&mut b, across, entity, given);
    take(&mut b, state, key);
    let take = b.finish();

    // events_clear(): a race resolved.
    let mut b = FnBuilder::new(task_rt::EVENTS_CLEAR, vec![], vec![]);
    let s = st(&mut b, state);
    b.store(MemTy::I32, l(s), S_EVENTS, i32c(0));
    b.ret(vec![]);
    vec![on, take, b.finish()]
}

/// An event's key as the runtime keeps it: less its top bit.
fn event_key(b: &mut FnBuilder, key: Local) -> Local {
    b.bin64(BinOp::And, l(key), i64c(i64::MAX))
}

/// The key a pause waits on for event `given` about `entity` (0 for the run's own
/// carrier): a dependency's event's signal on the carrier it is about, the
/// carrier's signal ([`CARRIER_KEY`]) when the entity is another carrier and the
/// event is one of the mod's own it waits for there, else the event's own key.
fn signal_or_own(b: &mut FnBuilder, across: &Across<'_>, entity: Local, given: Local) -> Local {
    let key = carrier_or_own(b, across.carriers, entity, given);
    if across.mods.is_empty() {
        return key;
    }
    let listed = b.set(ValTy::I32, Expr::Op(i32c(0)));
    for k in across.mods {
        let is = b.bin64(BinOp::Eq, l(given), i64c(*k));
        b.assign(listed, Expr::Bin(BinOp::Or, ValTy::I32, l(listed), l(is)));
    }
    b.if_(l(listed), |b| {
        // The carrier: the entity named, else the run's own; a host of singletons
        // has one, 0, as the raising run names it.
        let on = b.set(ValTy::I64, Expr::Op(i64c(0)));
        if across.by_handle {
            b.assign(on, Expr::Op(l(entity)));
            let own = b.bin64(BinOp::Eq, l(entity), i64c(0));
            b.if_(l(own), |b| {
                let here = b.call_fn(patina_ir::RUN_HANDLE, vec![], &[ValTy::I64])[0];
                b.assign(on, Expr::Op(l(here)));
            });
        }
        let k = b.call_fn(CARRIER_KEY, vec![l(on), l(given)], &[ValTy::I64])[0];
        b.assign(key, Expr::Op(l(k)));
    });
    key
}

/// The key a pause waits on for event `given` about `entity`: the carrier's signal
/// ([`CARRIER_KEY`]) when the entity is another carrier and the event is one of
/// `carriers`, else the event's own key.
fn carrier_or_own(b: &mut FnBuilder, carriers: &[i64], entity: Local, given: Local) -> Local {
    let key = event_key(b, given);
    if carriers.is_empty() {
        return key;
    }
    let here = b.call_fn(patina_ir::RUN_HANDLE, vec![], &[ValTy::I64])[0];
    let elsewhere = b.bin64(BinOp::Ne, l(entity), l(here));
    let some = b.bin64(BinOp::Ne, l(entity), i64c(0));
    let other = b.bin32(BinOp::And, l(elsewhere), l(some));
    let listed = b.set(ValTy::I32, Expr::Op(i32c(0)));
    for k in carriers {
        let is = b.bin64(BinOp::Eq, l(given), i64c(*k));
        b.assign(listed, Expr::Bin(BinOp::Or, ValTy::I32, l(listed), l(is)));
    }
    let both = b.bin32(BinOp::And, l(other), l(listed));
    b.if_(l(both), |b| {
        let k = b.call_fn(CARRIER_KEY, vec![l(entity), l(given)], &[ValTy::I64])[0];
        b.assign(key, Expr::Op(l(k)));
    });
    key
}

/// `patina.generic.carrier_event_key(handle i64, key i64) -> i64`: the key a wait on
/// a carrier's event listens on ([`patina_ir::carrier_event_key`], the same mixing).
pub(in crate::generic) const CARRIER_KEY: &str = "patina.generic.carrier_event_key";

/// [`CARRIER_KEY`].
pub(in crate::generic) fn carrier_key_fn() -> Function {
    let mut b = FnBuilder::new(CARRIER_KEY, vec![ValTy::I64; 2], vec![ValTy::I64]);
    let k = b.bin64(BinOp::And, l(b.param(1)), i64c(i64::MAX));
    for part in [l(b.param(0)), i64c(patina_ir::CARRIER_EVENT_DOMAIN)] {
        let x = b.bin64(BinOp::Xor, l(k), part);
        let y = b.bin64(BinOp::Mul, l(x), i64c(patina_ir::FNV_PRIME));
        b.assign(k, Expr::Op(l(y)));
    }
    let key = b.bin64(BinOp::Or, l(k), i64c(i64::MIN));
    b.ret(vec![l(key)]);
    b.finish()
}

/// [`task_rt::GONE_ON`] on a host that wakes waits on other carriers' events. On
/// one that sends gone notices (`gone`, `guest.instances.gone`) the pause also
/// waits for the carrier's ([`patina_ir::carrier_gone_key`]), and the resume it
/// makes finds the carrier gone ([`came_of_gone`]), so the wait ends with `none`.
/// On any other the pause waits for the event alone.
pub(in crate::generic) fn gone_on_fn(gone: bool) -> Function {
    let mut b = FnBuilder::new(task_rt::GONE_ON, vec![ValTy::I64], vec![]);
    if gone {
        let handle = b.param(0);
        let key = gone_key(&mut b, handle);
        b.call_fn(task_rt::ON_SIGNAL, vec![l(key)], &[]);
    }
    b.ret(vec![]);
    b.finish()
}

/// The key carrier `handle`'s gone notice comes on ([`patina_ir::carrier_gone_key`]).
fn gone_key(b: &mut FnBuilder, handle: Local) -> Local {
    let event = i64c(patina_ir::GONE_EVENT_KEY);
    b.call_fn(CARRIER_KEY, vec![l(handle), event], &[ValTy::I64])[0]
}

/// Whether this resume came of carrier `handle`'s gone notice: read, not taken, so
/// every handle the resume finds again of that carrier is gone.
pub(super) fn came_of_gone(b: &mut FnBuilder, state: GlobalId, handle: Local) -> Local {
    let key = gone_key(b, handle);
    let s = st(b, state);
    let woke = b.load(MemTy::I64, l(s), S_WOKE_KEY);
    b.bin64(BinOp::Eq, l(woke), l(key))
}

/// What the pause waits for, one key more (`key`, as it is kept); a pause that
/// would wait for more than it can fails the run, saying `why`.
pub(super) fn push_key(b: &mut FnBuilder, state: GlobalId, why: patina_ir::DataId, key: Local) {
    let s = st(b, state);
    let n = b.load(MemTy::I32, l(s), S_EVENTS);
    let over = b.bin32(BinOp::GeS, l(n), i32c(MOST));
    b.if_(l(over), |b| {
        b.call_fn(
            crate::entries::FAIL_HERE,
            vec![Operand::Data(why), i32c(TOO_MANY.len() as i32)],
            &[],
        );
    });
    let off = b.bin32(BinOp::Mul, l(n), i32c(8));
    let off = b.bin32(BinOp::Add, l(off), i32c(S_KEYS));
    let e = b.bin32(BinOp::Add, l(s), l(off));
    b.store(MemTy::I64, l(e), 0, l(key));
    let n1 = b.bin32(BinOp::Add, l(n), i32c(1));
    b.store(MemTy::I32, l(s), S_EVENTS, l(n1));
}

/// Whether this resume came of what `want` keys (as it is kept), taken so nothing
/// else reads it: `(taken, ptr, len)` given back.
pub(super) fn take(b: &mut FnBuilder, state: GlobalId, want: Local) {
    let s = st(b, state);
    let key = b.load(MemTy::I64, l(s), S_WOKE_KEY);
    let same = b.bin64(BinOp::Eq, l(key), l(want));
    let some = b.bin64(BinOp::Ne, l(key), i64c(0));
    let taken = b.bin32(BinOp::And, l(same), l(some));
    b.if_(l(taken), |b| {
        b.store(MemTy::I64, l(s), S_WOKE_KEY, i64c(0));
        let p = b.load(MemTy::I32, l(s), S_WOKE_PTR);
        let n = b.load(MemTy::I32, l(s), S_WOKE_LEN);
        b.ret(vec![i32c(1), l(p), l(n)]);
    });
    b.ret(vec![i32c(0), i32c(0), i32c(0)]);
}

/// [`DELIVER`]: each kept task that waits for `key`, paused at or before byte `at`
/// of the queue and not yet woken, woken by the event.
pub(super) fn deliver(p: &Paused<'_>) -> Function {
    let mut b = FnBuilder::new(
        DELIVER,
        vec![ValTy::I64, ValTy::I32, ValTy::I32, ValTy::I32],
        vec![],
    );
    let (key, at, bytes, len) = (b.param(0), b.param(1), b.param(2), b.param(3));
    p.each_kept(&mut b, |b, rec, _| {
        let woke = b.load(MemTy::I64, l(rec), WOKE_KEY);
        let free = b.bin64(BinOp::Eq, l(woke), i64c(0));
        let from = b.load(MemTy::I32, l(rec), WAIT_FROM);
        let after = b.bin32(BinOp::GeS, l(at), l(from));
        let open = b.bin32(BinOp::And, l(free), l(after));
        b.if_(l(open), |b| {
            let keys = b.load(MemTy::I32, l(rec), WAITS);
            let n = b.load(MemTy::I32, l(rec), WAIT_N);
            let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
            b.loop_(|b| {
                let done = b.bin32(BinOp::GeS, l(k), l(n));
                b.emit(Inst::BrIf(l(done), 1));
                let off = b.bin32(BinOp::Mul, l(k), i32c(8));
                let e = b.bin32(BinOp::Add, l(keys), l(off));
                let its = b.load(MemTy::I64, l(e), 0);
                let is = b.bin64(BinOp::Eq, l(its), l(key));
                b.if_(l(is), |b| {
                    b.store(MemTy::I64, l(rec), WOKE_KEY, l(key));
                    b.store(MemTy::I32, l(rec), WOKE_PTR, l(bytes));
                    b.store(MemTy::I32, l(rec), WOKE_LEN, l(len));
                    b.store(MemTy::I32, l(rec), WAIT_N, i32c(0));
                });
                b.emit(Inst::BrIf(l(is), 1));
                b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
                b.emit(Inst::Br(0));
            });
        });
    });
    b.ret(vec![]);
    b.finish()
}

/// A new record's event fields: waiting for nothing, woken by nothing.
pub(super) fn fill(b: &mut FnBuilder, rec: Local) {
    b.store(MemTy::I32, l(rec), WAITS, i32c(0));
    b.store(MemTy::I32, l(rec), WAIT_N, i32c(0));
    b.store(MemTy::I64, l(rec), WOKE_KEY, i64c(0));
    b.store(MemTy::I32, l(rec), WOKE_PTR, i32c(0));
    b.store(MemTy::I32, l(rec), WOKE_LEN, i32c(0));
    b.store(MemTy::I32, l(rec), WAIT_FROM, i32c(0));
}

/// Whether an event woke the task at `rec`: it is due at the next resume.
pub(super) fn woken(b: &mut FnBuilder, rec: Local) -> Local {
    let woke = b.load(MemTy::I64, l(rec), WOKE_KEY);
    b.bin64(BinOp::Ne, l(woke), i64c(0))
}

/// At a task's resume, its state block `s` made: the event that woke it, for the
/// wait to take, and a pause that waits for none yet. The record lets it go.
pub(super) fn begin(b: &mut FnBuilder, rec: Local, s: Local) {
    let key = b.load(MemTy::I64, l(rec), WOKE_KEY);
    b.store(MemTy::I64, l(s), S_WOKE_KEY, l(key));
    let p = b.load(MemTy::I32, l(rec), WOKE_PTR);
    b.store(MemTy::I32, l(s), S_WOKE_PTR, l(p));
    let n = b.load(MemTy::I32, l(rec), WOKE_LEN);
    b.store(MemTy::I32, l(s), S_WOKE_LEN, l(n));
    b.store(MemTy::I32, l(s), S_EVENTS, i32c(0));
    b.store(MemTy::I64, l(rec), WOKE_KEY, i64c(0));
}

/// A task that paused again: the record keeps the keys its pause listed in `s`, and
/// the queue's length now (`queue_len`), so it hears only what is raised after.
pub(super) fn kept(b: &mut FnBuilder, rec: Local, s: Local, queue_len: GlobalId) {
    let n = b.load(MemTy::I32, l(s), S_EVENTS);
    let bytes = b.bin32(BinOp::Mul, l(n), i32c(8));
    let keys = b.call_fn(runtime::ALLOC, vec![l(bytes), i32c(8)], &[ValTy::I32])[0];
    let from = b.bin32(BinOp::Add, l(s), i32c(S_KEYS));
    b.emit(Inst::Copy {
        dst: l(keys),
        src: l(from),
        len: l(bytes),
    });
    b.store(MemTy::I32, l(rec), WAITS, l(keys));
    b.store(MemTy::I32, l(rec), WAIT_N, l(n));
    b.store(MemTy::I32, l(rec), WAIT_FROM, Operand::Global(queue_len));
}

/// A task's event part in its unit's section, after its head when the head's byte
/// 19 is 1: how many keys it waits for (`u32`), its woken event's byte count
/// (`u32`) and key (`i64`), the keys (`i64` each), then the woken event's bytes.
pub(super) const PART_HEAD: i32 = 16;

/// Whether the task at `rec` has an event part: it waits for one, or one woke it.
pub(super) fn has_part(b: &mut FnBuilder, rec: Local) -> Local {
    let n = b.load(MemTy::I32, l(rec), WAIT_N);
    let waits = b.bin32(BinOp::Ne, l(n), i32c(0));
    let woke = woken(b, rec);
    b.bin32(BinOp::Or, l(waits), l(woke))
}

/// The bytes the task's event part takes, when it has one.
pub(super) fn part_size(b: &mut FnBuilder, rec: Local) -> Local {
    let n = b.load(MemTy::I32, l(rec), WAIT_N);
    let keys = b.bin32(BinOp::Mul, l(n), i32c(8));
    let len = b.load(MemTy::I32, l(rec), WOKE_LEN);
    let woke = woken(b, rec);
    let len = b.bin32(BinOp::Mul, l(len), l(woke));
    let size = b.bin32(BinOp::Add, l(keys), l(len));
    b.bin32(BinOp::Add, l(size), i32c(PART_HEAD))
}

/// Write the task's event part at `q` (advancing it).
pub(super) fn encode_part(b: &mut FnBuilder, rec: Local, q: Local) {
    let n = b.load(MemTy::I32, l(rec), WAIT_N);
    let woke = woken(b, rec);
    let len = b.load(MemTy::I32, l(rec), WOKE_LEN);
    let len = b.bin32(BinOp::Mul, l(len), l(woke));
    let key = b.load(MemTy::I64, l(rec), WOKE_KEY);
    b.store(MemTy::I32, l(q), 0, l(n));
    b.store(MemTy::I32, l(q), 4, l(len));
    b.store(MemTy::I64, l(q), 8, l(key));
    let at = b.bin32(BinOp::Add, l(q), i32c(PART_HEAD));
    let keys = b.load(MemTy::I32, l(rec), WAITS);
    let kb = b.bin32(BinOp::Mul, l(n), i32c(8));
    b.emit(Inst::Copy {
        dst: l(at),
        src: l(keys),
        len: l(kb),
    });
    let at = b.bin32(BinOp::Add, l(at), l(kb));
    let src = b.load(MemTy::I32, l(rec), WOKE_PTR);
    b.emit(Inst::Copy {
        dst: l(at),
        src: l(src),
        len: l(len),
    });
    let end = b.bin32(BinOp::Add, l(at), l(len));
    b.assign(q, Expr::Op(l(end)));
}

/// A task's event part, read: its fields, where they are in the bytes, kept for
/// the record ([`keep_part`]).
pub(super) struct Part {
    keys: Local,
    n: Local,
    key: Local,
    ptr: Local,
    len: Local,
}

/// Read the event part at `q` (advancing it), up to `end`, when `flag` says there
/// is one (else a part of nothing). `bad` is set when the bytes end short or say
/// more than they hold.
pub(super) fn decode_part(
    b: &mut FnBuilder,
    flag: Local,
    q: Local,
    end: Local,
    bad: Local,
) -> Part {
    let part = Part {
        keys: b.set(ValTy::I32, Expr::Op(i32c(0))),
        n: b.set(ValTy::I32, Expr::Op(i32c(0))),
        key: b.set(ValTy::I64, Expr::Op(i64c(0))),
        ptr: b.set(ValTy::I32, Expr::Op(i32c(0))),
        len: b.set(ValTy::I32, Expr::Op(i32c(0))),
    };
    b.if_(l(flag), |b| {
        let have = b.bin32(BinOp::Sub, l(end), l(q));
        let short = b.bin32(BinOp::LtS, l(have), i32c(PART_HEAD));
        b.if_else(
            l(short),
            |b| b.assign(bad, Expr::Op(i32c(1))),
            |b| {
                let n = b.load(MemTy::I32, l(q), 0);
                let len = b.load(MemTy::I32, l(q), 4);
                let key = b.load(MemTy::I64, l(q), 8);
                let start = b.bin32(BinOp::Add, l(q), i32c(PART_HEAD));
                let kb = b.bin32(BinOp::Mul, l(n), i32c(8));
                let want = b.bin32(BinOp::Add, l(kb), l(len));
                let left = b.bin32(BinOp::Sub, l(end), l(start));
                let neg_n = b.bin32(BinOp::LtS, l(n), i32c(0));
                let many = b.bin32(BinOp::GtS, l(n), i32c(MOST));
                let neg_len = b.bin32(BinOp::LtS, l(len), i32c(0));
                let over = b.bin32(BinOp::GtS, l(want), l(left));
                let w1 = b.bin32(BinOp::Or, l(neg_n), l(many));
                let w2 = b.bin32(BinOp::Or, l(neg_len), l(over));
                let wrong = b.bin32(BinOp::Or, l(w1), l(w2));
                b.if_else(
                    l(wrong),
                    |b| b.assign(bad, Expr::Op(i32c(1))),
                    |b| {
                        b.assign(part.n, Expr::Op(l(n)));
                        b.assign(part.keys, Expr::Op(l(start)));
                        b.assign(part.key, Expr::Op(l(key)));
                        let p = b.bin32(BinOp::Add, l(start), l(kb));
                        b.assign(part.ptr, Expr::Op(l(p)));
                        b.assign(part.len, Expr::Op(l(len)));
                        let next = b.bin32(BinOp::Add, l(p), l(len));
                        b.assign(q, Expr::Op(l(next)));
                    },
                );
            },
        );
    });
    part
}

/// A decoded record given the part's fields (after [`fill`]).
pub(super) fn keep_part(b: &mut FnBuilder, rec: Local, part: &Part) {
    b.store(MemTy::I32, l(rec), WAITS, l(part.keys));
    b.store(MemTy::I32, l(rec), WAIT_N, l(part.n));
    b.store(MemTy::I64, l(rec), WOKE_KEY, l(part.key));
    b.store(MemTy::I32, l(rec), WOKE_PTR, l(part.ptr));
    b.store(MemTy::I32, l(rec), WOKE_LEN, l(part.len));
}
