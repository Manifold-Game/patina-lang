//! The mods a transaction's calls entered, kept as they were until it ends.
//!
//! A call into another mod is part of the caller's run (`docs/decisions.md`,
//! Failure): when the caller, or a call that can fail around it, fails, what the
//! callee did is undone with it, however the callee's own run ended. The toy keeps
//! that as it keeps its ledger ([`super::ledger`]): each transaction (`begin`, a
//! run or a call within one that can fail) is a level, and the first call into a mod
//! within a level keeps the mod's state as it was ([`Entered::enter`]), with the
//! store's persisted vars. A level that ends kept gives what it kept to the level
//! around it, which keeps its own older copy where it has one; a level undone gives
//! back each mod's state, the store and the length of the outbox at its begin
//! ([`Undo`]), and the runner puts them back. A run that traps undoes every level.
//!
//! A runner keeps a mod's state in its own form (`S`): the bytes of `save-state` on
//! the built tiers, a copy of the world on the interpreter.

use std::collections::BTreeMap;

/// The levels of the open transactions, outermost first.
#[derive(Debug)]
pub struct Entered<S> {
    levels: Vec<Level<S>>,
}

impl<S> Default for Entered<S> {
    fn default() -> Self {
        Entered { levels: Vec::new() }
    }
}

/// One open transaction: each mod a call entered within it, as it was, the store
/// as it was when the first was, and how much the outbox held at its begin.
#[derive(Debug)]
struct Level<S> {
    mods: BTreeMap<usize, S>,
    store: Option<crate::run::store::Store>,
    sent: usize,
}

/// What an undone transaction puts back: each mod a call entered within it, the
/// store when any was (`None`: nothing in it wrote the store), and the outbox's
/// length at its begin.
#[derive(Debug)]
pub struct Undo<S> {
    /// Each entered mod's state, by its index among the mods running together.
    pub mods: BTreeMap<usize, S>,
    /// The store as it was before the first call into a mod.
    pub store: Option<crate::run::store::Store>,
    /// How much the outbox held at the transaction's begin: what was sent after is
    /// dropped.
    pub sent: usize,
}

impl<S> Entered<S> {
    /// A transaction begins, the outbox holding `sent`.
    pub fn begin(&mut self, sent: usize) {
        self.levels.push(Level {
            mods: BTreeMap::new(),
            store: None,
            sent,
        });
    }

    /// Whether a call into mod `m` must keep its state first: the innermost open
    /// transaction keeps none of it yet.
    pub fn entering(&self, m: usize) -> bool {
        self.levels.last().is_some_and(|l| !l.mods.contains_key(&m))
    }

    /// Mod `m`'s state `state` kept in the innermost transaction, as it was before
    /// a call entered it, with `store` when the transaction keeps none yet.
    pub fn enter(&mut self, m: usize, state: S, store: &crate::run::store::Store) {
        if let Some(l) = self.levels.last_mut() {
            l.store.get_or_insert_with(|| store.clone());
            l.mods.entry(m).or_insert(state);
        }
    }

    /// The innermost transaction ends: kept when `keep` (what it kept joins the
    /// transaction around it), else undone, and what to put back given.
    pub fn end(&mut self, keep: bool) -> Option<Undo<S>> {
        let level = self.levels.pop()?;
        if !keep {
            return Some(Undo {
                mods: level.mods,
                store: level.store,
                sent: level.sent,
            });
        }
        if let Some(outer) = self.levels.last_mut() {
            if outer.store.is_none() {
                outer.store = level.store;
            }
            for (m, s) in level.mods {
                outer.mods.entry(m).or_insert(s);
            }
        }
        None
    }

    /// A run that trapped: every open transaction undone, what to put back given.
    pub fn abort(&mut self) -> Option<Undo<S>> {
        while self.levels.len() > 1 {
            self.end(true);
        }
        self.end(false)
    }
}
