//! The toy's transactions on this tier: the ledger's, and the mods a call entered
//! in them ([`crate::run::entered`]), as the toy answers the built modules'
//! `ledger.begin` and `ledger.end`.
//!
//! A world a call enters is kept as it was ([`Saved`]) before the first call into
//! it within the innermost open transaction; when that transaction is undone, the
//! store and the outbox are put back at once, and the world by the mods' runner
//! (`Host::undone`), which alone reaches the other worlds.

use std::cell::RefCell;
use std::rc::Rc;

use patina_interp::Memory;
use patina_interp::world::Task;

use super::{Host, Interp};
use crate::run::entered::Undo;

/// A world as a call into it found it: what an undone transaction puts back.
pub(super) struct Saved {
    mem: Memory,
    globals: Vec<i32>,
    heap: u32,
    log: usize,
    seen: usize,
    tasks: Vec<Task>,
}

impl Interp<'_> {
    /// The world as it is now.
    pub(super) fn save(&self) -> Saved {
        Saved {
            mem: self.world.m.mem.clone(),
            globals: self.world.m.globals.clone(),
            heap: self.world.m.host.heap,
            log: self.world.m.host.log.len(),
            seen: self.seen,
            tasks: self.world.tasks.clone(),
        }
    }

    /// The world as `s` kept it; the tasks a body started and not yet joined
    /// dropped.
    pub(super) fn put_back(&mut self, s: Saved) {
        self.world.m.mem = s.mem;
        self.world.m.globals = s.globals;
        self.world.m.host.heap = s.heap;
        self.world.m.host.log.truncate(s.log);
        self.world.m.host.spawned.clear();
        self.seen = s.seen;
        self.world.tasks = s.tasks;
    }
}

/// A transaction begins: the ledger's, and the mods' a call enters.
pub(super) fn begin(host: &Rc<RefCell<Host>>) {
    let mut h = host.borrow_mut();
    h.ledger.begin();
    let sent = h.outbox.len();
    h.entered.begin(sent);
    let cancels = h.cancels.len();
    h.cancel_marks.push(cancels);
}

/// The innermost transaction ends, kept when `keep`; undone, what it changed is put
/// back ([`undo`]). False when the ledger refused to keep the outermost (it still
/// held a value): then it is undone too.
pub(super) fn end(host: &Rc<RefCell<Host>>, keep: bool) -> bool {
    let mut h = host.borrow_mut();
    let kept = h.ledger.end(keep);
    if let Some(cancels) = h.cancel_marks.pop()
        && !(keep && kept)
    {
        h.cancels.truncate(cancels);
    }
    if let Some(u) = h.entered.end(keep && kept) {
        undo(&mut h, u);
    }
    kept
}

/// A run that faulted: every open transaction undone.
pub(super) fn abort(host: &Rc<RefCell<Host>>) {
    let mut h = host.borrow_mut();
    h.ledger.abort();
    let marks = std::mem::take(&mut h.cancel_marks);
    if let Some(cancels) = marks.first() {
        h.cancels.truncate(*cancels);
    }
    if let Some(u) = h.entered.abort() {
        undo(&mut h, u);
    }
}

/// What an undone transaction changed put back: the outbox cut back and the store
/// at once, and the worlds it entered once the mods' runner next reaches them (the
/// world whose code ended the transaction is running, and only the runner reaches
/// the others): until then nothing reaches them.
fn undo(h: &mut Host, u: Undo<Saved>) {
    h.outbox.truncate(u.sent);
    if let Some(store) = u.store {
        h.store = store;
    }
    h.undone.extend(u.mods);
}
