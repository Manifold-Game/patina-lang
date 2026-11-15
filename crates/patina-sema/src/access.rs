//! What a body touches: the vars it reads and writes, the components whose
//! settings it reads, and whether its code can reach beyond its own entity, each
//! closed over the functions of the mod it calls.
//!
//! The backend loads an entity's parts into a frame for a run and writes back what
//! changed. Without this it loads and compares every part of every component the
//! run could reach, for every call; with it, a call onto another entity's
//! component reads the parts its function uses and writes back the parts it can
//! change, and a caller's own frames are left alone when the callee cannot come
//! back to them. The declarations a mod hands the engine say the same thing per
//! function.
//!
//! **A summary may say more than the code does, never less.** A read the summary
//! lacks would be a var seen at its starting value, and a write it lacks would be
//! lost. So anything this pass does not model exactly is `everything`: a body that
//! waits (its frames are kept across the wait by the task's own code), amounts,
//! an `upgrade`, a call to a function with no checked body.

use std::collections::{BTreeMap, BTreeSet};

use crate::thir::{BodyKind, ExprKind, Node, Place, Stmt, TypedBody, walk};

/// What a body touches, itself and through the functions of the mod it calls.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Access {
    /// The vars read: a component's index in the mod, and the var's in it.
    pub reads: BTreeSet<(u16, usize)>,
    /// The vars it may change.
    pub writes: BTreeSet<(u16, usize)>,
    /// The components whose settings it reads.
    pub settings: BTreeSet<u16>,
    /// Its code can reach another entity or another mod (a call onto another
    /// entity's component, a call through a trait), so code it does not name may
    /// run inside it, on any entity.
    pub reaches: bool,
    /// It may touch anything of the components its run reaches.
    pub everything: bool,
}

impl Access {
    /// Everything, reaching anywhere: what is assumed of code with no summary.
    pub fn unknown() -> Access {
        Access {
            reaches: true,
            everything: true,
            ..Access::default()
        }
    }

    fn absorb(&mut self, other: &Access) -> bool {
        let before = (
            self.reads.len(),
            self.writes.len(),
            self.settings.len(),
            self.reaches,
            self.everything,
        );
        self.reads.extend(other.reads.iter().copied());
        self.writes.extend(other.writes.iter().copied());
        self.settings.extend(other.settings.iter().copied());
        self.reaches |= other.reaches;
        self.everything |= other.everything;
        before
            != (
                self.reads.len(),
                self.writes.len(),
                self.settings.len(),
                self.reaches,
                self.everything,
            )
    }

    /// Whether var `var` of component `c` is read (or written: a part is encoded
    /// whole, so what is written is read first).
    pub fn reads_var(&self, c: u16, var: usize) -> bool {
        self.everything || self.reads.contains(&(c, var)) || self.writes.contains(&(c, var))
    }

    pub fn writes_var(&self, c: u16, var: usize) -> bool {
        self.everything || self.writes.contains(&(c, var))
    }

    pub fn reads_settings(&self, c: u16) -> bool {
        self.everything || self.settings.contains(&c)
    }

    /// Whether it may change any var at all.
    pub fn writes_any(&self) -> bool {
        self.everything || !self.writes.is_empty()
    }
}

/// A body to summarise: the component it belongs to (by index), which of the
/// component's functions it is (`None` for a handler or an upgrade), and its code.
pub struct BodyIn<'a> {
    pub component: usize,
    pub func: Option<usize>,
    pub body: &'a TypedBody,
}

/// What one body does itself, and the functions it calls.
fn own(b: &BodyIn<'_>) -> (Access, BTreeSet<(u16, usize)>) {
    let c = b.component as u16;
    let mut a = Access::default();
    let mut calls = BTreeSet::new();
    if b.body.kind == BodyKind::Upgrade {
        a = Access::unknown();
    }
    walk(&b.body.stmts, &mut |node| {
        match node {
            Node::Stmt(Stmt::Assign {
                place: Place::Var(i),
                op,
                ..
            }) => {
                a.writes.insert((c, *i));
                if op.is_some() {
                    a.reads.insert((c, *i));
                }
            }
            // A map's entry put in: its var is read and written [A5].
            Node::Stmt(Stmt::MapSet { var, value, .. }) => {
                a.reads.insert((c, *var));
                a.writes.insert((c, *var));
                // A unique value goes into the map's cell: not modelled exactly.
                if value.ty.is_unique() {
                    a.absorb(&Access::unknown());
                }
            }
            Node::Stmt(Stmt::ForMap { var, .. }) => {
                a.reads.insert((c, *var));
            }
            Node::Stmt(_) => {}
            Node::Expr(e) => match &e.kind {
                ExprKind::Var(i) | ExprKind::MapAll { var: i, .. } => {
                    a.reads.insert((c, *i));
                }
                ExprKind::MapKey { op, var, .. } => {
                    a.reads.insert((c, *var));
                    if *op == crate::thir::MapOp::Remove {
                        a.writes.insert((c, *var));
                        // Taken out of the map's cell: not modelled exactly.
                        if e.ty.is_unique() {
                            a.absorb(&Access::unknown());
                        }
                    }
                }
                ExprKind::Setting(_) => {
                    a.settings.insert(c);
                }
                ExprKind::NeedVar { component, var } => {
                    a.reads.insert((*component, *var));
                }
                ExprKind::Call {
                    component,
                    func,
                    waits,
                    ..
                } => {
                    calls.insert((*component, *func));
                    if waits.is_some() {
                        a.absorb(&Access::unknown());
                    }
                }
                ExprKind::Start {
                    component, func, ..
                } => {
                    calls.insert((*component, *func));
                }
                ExprKind::RemoteCall { .. } | ExprKind::TraitCall { .. } => a.reaches = true,
                // Not modelled exactly: see the module's note.
                ExprKind::Wait(_)
                | ExprKind::Mint { .. }
                | ExprKind::AmountVar { .. }
                | ExprKind::AmountHeld { .. }
                | ExprKind::OldField(_) => {
                    a.absorb(&Access::unknown());
                }
                _ => {}
            },
        }
        true
    });
    (a, calls)
}

/// Each body's summary, in the order given.
pub fn summaries(bodies: &[BodyIn<'_>]) -> Vec<Access> {
    let mut out = Vec::with_capacity(bodies.len());
    let mut calls = Vec::with_capacity(bodies.len());
    for b in bodies {
        let (a, c) = own(b);
        out.push(a);
        calls.push(c);
    }
    let by_fn: BTreeMap<(u16, usize), usize> = bodies
        .iter()
        .enumerate()
        .filter_map(|(i, b)| Some(((b.component as u16, b.func?), i)))
        .collect();
    // A fixed point: a function is as wide as everything it calls, calls that
    // come back round included.
    let unknown = Access::unknown();
    loop {
        let mut changed = false;
        for i in 0..out.len() {
            for callee in &calls[i] {
                let theirs = match by_fn.get(callee) {
                    Some(&j) if j == i => continue,
                    Some(&j) => out[j].clone(),
                    None => unknown.clone(),
                };
                changed |= out[i].absorb(&theirs);
            }
        }
        if !changed {
            return out;
        }
    }
}
