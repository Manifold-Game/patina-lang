//! What a body touches: the vars it reads and writes, the components whose
//! settings it reads, whether its code can reach beyond its own entity, and what
//! the code it reaches there may touch, each closed over the functions of the mod
//! it calls.
//!
//! The backend loads an entity's parts into a frame for a run and writes back what
//! changed. Without this it loads and compares every part of every component the
//! run could reach, for every call; with it, a call onto another entity's
//! component reads the parts its function uses and writes back the parts it can
//! change, and a caller's own frames are left alone when the callee cannot come
//! back to them: when it stays on its own entity, or when nothing it reaches can
//! touch a component the caller holds (`elsewhere`). The declarations a mod hands
//! the engine say the same thing per function.
//!
//! **A summary may say more than the code does, never less.** A read the summary
//! lacks would be a var seen at its starting value, and a write it lacks would be
//! lost. So anything this pass does not model exactly is `everything`: a body that
//! waits (its frames are kept across the wait by the task's own code), amounts and
//! a map entry's cell, an `upgrade`, a call to a function with no checked body. An
//! amount's call and a cell run no code of a mod's, so they reach nowhere else; a
//! wait, an `upgrade` and a call with no summary may reach anything.

use std::collections::{BTreeMap, BTreeSet};

use crate::items::ComponentSig;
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
    /// What the code it reaches may touch, on whatever entity it runs, its own
    /// included: the mod's components whose parts that code may read or write.
    pub elsewhere: BTreeSet<u16>,
    /// The code it reaches may touch anything: a call through a trait, or a
    /// function with no summary.
    pub elsewhere_any: bool,
}

impl Access {
    /// Everything, reaching anywhere: what is assumed of code with no summary.
    pub fn unknown() -> Access {
        Access {
            reaches: true,
            everything: true,
            elsewhere_any: true,
            ..Access::default()
        }
    }

    /// Whether a call of this function on another entity is guarded by what the
    /// caller holds: its code reaches further, but only to `elsewhere`. (Code that
    /// stays on its entity needs only the two entities compared; code that may
    /// touch anything always needs the caller's frames in the host.)
    pub fn guard_reads_frames(&self) -> bool {
        self.reaches && !self.elsewhere_any && !self.elsewhere.is_empty()
    }

    /// Code that runs elsewhere and may touch anything there: a call on another
    /// entity of a function with no summary. What the caller touches itself is
    /// not changed by it.
    fn anywhere() -> Access {
        Access {
            reaches: true,
            elsewhere_any: true,
            ..Access::default()
        }
    }

    /// Anything of the components its run reaches, and nothing beyond: a host's
    /// amount call or a map entry's cell, which runs no code of a mod's.
    fn here() -> Access {
        Access {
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
            self.elsewhere.len(),
            self.elsewhere_any,
        );
        self.reads.extend(other.reads.iter().copied());
        self.writes.extend(other.writes.iter().copied());
        self.settings.extend(other.settings.iter().copied());
        self.reaches |= other.reaches;
        self.everything |= other.everything;
        self.elsewhere.extend(other.elsewhere.iter().copied());
        self.elsewhere_any |= other.elsewhere_any;
        before
            != (
                self.reads.len(),
                self.writes.len(),
                self.settings.len(),
                self.reaches,
                self.everything,
                self.elsewhere.len(),
                self.elsewhere_any,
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

/// Functions of the mod a body calls: a component's index and the function's.
type Calls = BTreeSet<(u16, usize)>;

/// What one body does itself, the functions it calls on its own entity, and those
/// it calls on another.
fn own(b: &BodyIn<'_>) -> (Access, Calls, Calls) {
    let c = b.component as u16;
    let mut a = Access::default();
    let mut calls = BTreeSet::new();
    let mut remote = BTreeSet::new();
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
                    a.absorb(&Access::here());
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
                // A change to a list in a component var: its var is read and
                // written [lang-core-2].
                ExprKind::ListEdit {
                    place: Place::Var(i),
                    ..
                } => {
                    a.reads.insert((c, *i));
                    a.writes.insert((c, *i));
                }
                ExprKind::MapKey { op, var, .. } => {
                    a.reads.insert((c, *var));
                    if *op == crate::thir::MapOp::Remove {
                        a.writes.insert((c, *var));
                        // Taken out of the map's cell: not modelled exactly.
                        if e.ty.is_unique() {
                            a.absorb(&Access::here());
                        }
                    }
                }
                ExprKind::Setting(_) => {
                    a.settings.insert(c);
                }
                ExprKind::NeedVar { component, var } => {
                    a.reads.insert((*component, *var));
                }
                ExprKind::NeedSetting { component, .. } => {
                    a.settings.insert(*component);
                }
                // Another entity's, read through the engine as this machine holds
                // it, not through the run's frames: only its settings are noted,
                // so their part goes to clients [D3].
                ExprKind::RemoteRead {
                    component,
                    setting: true,
                    ..
                } => {
                    a.settings.insert(*component);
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
                ExprKind::RemoteCall {
                    component, func, ..
                } => {
                    a.reaches = true;
                    remote.insert((*component, *func));
                }
                ExprKind::TraitCall { .. } | ExprKind::ScriptCall { .. } => {
                    a.reaches = true;
                    a.elsewhere_any = true;
                }
                // `team.add(QuestProgress)`: the component's parts on another
                // entity [rung 13].
                ExprKind::AddComponent { component, .. } => {
                    a.reaches = true;
                    a.elsewhere.insert(*component);
                }
                // Not modelled exactly: see the module's note. An amount's call
                // runs no code of a mod's: what it touches is the run's own.
                ExprKind::Mint { .. }
                | ExprKind::AmountVar { .. }
                | ExprKind::AmountHeld { .. } => {
                    a.absorb(&Access::here());
                }
                ExprKind::Wait(_) | ExprKind::OldField(_) => {
                    a.absorb(&Access::unknown());
                }
                _ => {}
            },
        }
        true
    });
    (a, calls, remote)
}

/// The components a run of component `c` reaches on its entity: `c` and, closed
/// over, the components each needs.
pub fn reach(components: &[ComponentSig], c: usize) -> Vec<usize> {
    let mut out = vec![c];
    let mut k = 0;
    while k < out.len() {
        for n in &components[out[k]].needs {
            // A component by its name: a struct's holder may share one.
            if let Some(i) = components
                .iter()
                .position(|x| x.is_component() && x.name == n.component)
                && !out.contains(&i)
            {
                out.push(i);
            }
        }
        k += 1;
    }
    out
}

/// What a call of `theirs`, a function of component `c`, on another entity may
/// touch, there or further: its component's parts, the vars and settings it
/// reads and writes, every part its run reaches when it may touch anything, and
/// what it reaches further.
fn there(c: u16, theirs: &Access, components: &[ComponentSig]) -> Access {
    if theirs.everything && usize::from(c) >= components.len() {
        return Access::anywhere();
    }
    let mut touched: BTreeSet<u16> = theirs
        .reads
        .iter()
        .chain(&theirs.writes)
        .map(|(c, _)| *c)
        .chain(theirs.settings.iter().copied())
        .chain(theirs.elsewhere.iter().copied())
        .collect();
    touched.insert(c);
    if theirs.everything {
        touched.extend(
            reach(components, usize::from(c))
                .into_iter()
                .map(|i| i as u16),
        );
    }
    Access {
        reaches: true,
        elsewhere: touched,
        elsewhere_any: theirs.elsewhere_any,
        ..Access::default()
    }
}

/// How a call reaches its callee ([`summaries`]'s edge).
#[derive(Clone, Copy, Debug)]
enum Reach {
    /// On the caller's own entity: the callee's summary is the caller's too.
    Here,
    /// On another entity's component `.0`: what the callee may touch there.
    There(u16),
}

/// Each body's summary, in the order given. `components` are the mod's, which
/// the bodies' indices name.
pub fn summaries(bodies: &[BodyIn<'_>], components: &[ComponentSig]) -> Vec<Access> {
    use crate::summary::Call;
    let by_fn: BTreeMap<(u16, usize), usize> = bodies
        .iter()
        .enumerate()
        .filter_map(|(i, b)| Some(((b.component as u16, b.func?), i)))
        .collect();
    let mut own = Vec::with_capacity(bodies.len());
    let mut calls: Vec<Vec<Call<Reach>>> = Vec::with_capacity(bodies.len());
    for (i, b) in bodies.iter().enumerate() {
        let (a, local, remote) = self::own(b);
        own.push(a);
        // A function is as wide as everything it calls, calls that come back round
        // included; then a call on another entity: what its code may touch,
        // wherever it runs.
        let mut out: Vec<Call<Reach>> = local
            .iter()
            .filter_map(|callee| match by_fn.get(callee) {
                Some(&j) if j == i => None,
                found => Some(Call {
                    callee: found.copied(),
                    edge: Reach::Here,
                }),
            })
            .collect();
        out.extend(remote.iter().map(|callee| Call {
            callee: by_fn.get(callee).copied(),
            edge: Reach::There(callee.0),
        }));
        calls.push(out);
    }
    crate::summary::summarize_by(own, &calls, |out, callee, reach| {
        let theirs = match (reach, callee) {
            (Reach::Here, Some(a)) => a.clone(),
            (Reach::Here, None) => Access::unknown(),
            (Reach::There(c), Some(a)) => there(*c, a, components),
            (Reach::There(_), None) => Access::anywhere(),
        };
        out.absorb(&theirs)
    })
}
