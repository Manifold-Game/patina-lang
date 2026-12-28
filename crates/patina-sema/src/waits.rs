//! Which functions of a mod wait [M3]: those with a `wait` of their own, and every
//! function that calls one, closed over the calls between them
//! ([`crate::summary`]).
//!
//! Whether a function waits is part of its signature: a call of it pauses the
//! caller, `start` takes only one that does (P0813), and a handler whose code waits
//! runs as a task. So it is settled before any body is checked, from the calls each
//! body makes as written ([`body_calls`]). Most calls name their callee there: `f()`
//! (the unit's own), `hinge.toggle()` (a need's), `bell.Bell.toll()` (a unit's on
//! another entity, by its name). A call through a value, `b.toll()` after `if let b
//! = e.Bell?`, names no unit: only the value's type says whose `toll` it is, and
//! only the body's check knows the type.
//!
//! [`settle`] closes the gap without checking every body twice. The written calls
//! give a first answer; a function that doesn't wait by them, but would if a call
//! of it through a value reached some unit's function of that name that may wait, is
//! *open*. Each open function's body is checked once ([`calls_in`] reads the calls
//! its typed tree makes, whose callees the check resolved), and the answer is worked
//! out again with those calls in place of the guesses. A function's calls don't
//! depend on which functions wait (types never do), so one round settles them all,
//! and a mod with no open function checks nothing early.

use std::collections::BTreeMap;

use patina_syntax::{SyntaxKind, SyntaxNode, ast};

use crate::items::UnitSig;
use crate::summary::{Call, summarize};
use crate::thir::{ExprKind, Node, TypedBody, walk};

/// A call a function's body makes, as written: what [`mark_waits`] reads its
/// callee from.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CallTo {
    /// `count_down()`: a function of the caller's own unit.
    Own(String),
    /// `hinge.toggle()` or `bell.Bell.toll()`: function `.1` of the unit `.0`
    /// names, a need or a unit by its name. A name that is neither (a local, a
    /// var) holds a value, and the call is one [`CallTo::Through`] would be.
    Named(String, String),
    /// `e.Bell?.toll()`, `found[0].toll()`: function `.0` called on a value the
    /// signatures can't type. It is a unit's only if the value is a handle.
    Through(String),
}

impl CallTo {
    /// The function's name.
    pub fn name(&self) -> &str {
        match self {
            CallTo::Own(f) | CallTo::Named(_, f) | CallTo::Through(f) => f,
        }
    }
}

/// What a body does that matters to its signature: whether it has a `wait` of its
/// own, and the calls it makes (a `start f()` is not a call: it runs alongside).
pub fn body_calls(body: &SyntaxNode) -> (bool, Vec<CallTo>) {
    fn walk(n: &SyntaxNode, waits: &mut bool, calls: &mut Vec<CallTo>) {
        match n.kind {
            SyntaxKind::WaitExpr => *waits = true,
            SyntaxKind::StartExpr => return,
            SyntaxKind::CallExpr => {
                if let Some(e) = ast::Expr::cast(n)
                    && let ast::ExprKind::Call {
                        callee: Some(c), ..
                    } = e.kind()
                {
                    calls.extend(call_to(c));
                }
            }
            _ => {}
        }
        for c in n.nodes() {
            walk(c, waits, calls);
        }
    }
    let (mut waits, mut calls) = (false, Vec::new());
    walk(body, &mut waits, &mut calls);
    calls.sort();
    calls.dedup();
    (waits, calls)
}

/// The call a callee expression makes, as written.
fn call_to(callee: ast::Expr<'_>) -> Option<CallTo> {
    use ast::ExprKind as K;
    match callee.kind() {
        K::Name(t) => Some(CallTo::Own(t.text.clone())),
        K::Field {
            base: Some(b),
            name: Some(m),
        } => Some(match b.kind() {
            K::Name(t) => CallTo::Named(t.text.clone(), m.text.clone()),
            // A call on another entity's unit, by the unit's name (`bell.Bell.toll()`):
            // one that waits makes this function wait with it [M3; patina-1.0.md 166].
            K::Field { name: Some(c), .. } => CallTo::Named(c.text.clone(), m.text.clone()),
            _ => CallTo::Through(m.text.clone()),
        }),
        K::OptField { name: Some(m), .. } => Some(CallTo::Through(m.text.clone())),
        _ => None,
    }
}

/// Which functions of the mod wait, by the calls each body makes as written, with
/// the calls of `checked` functions (by unit and function index) read from their
/// checked bodies instead ([`calls_in`]). [`settle`] says when to check them.
pub fn mark_waits(units: &mut [UnitSig], checked: &BTreeMap<(usize, usize), Vec<(usize, usize)>>) {
    let graph = Graph::of(units);
    let calls: Vec<Vec<Call<()>>> = (graph.nodes.iter().enumerate())
        .map(|(i, &(ci, fi))| match checked.get(&(ci, fi)) {
            Some(typed) => typed
                .iter()
                .filter_map(|&(u, f)| graph.index(u, f))
                .map(Call::to)
                .collect(),
            None => graph.named[i].iter().copied().map(Call::to).collect(),
        })
        .collect();
    let waits = summarize(graph.own(units), &calls);
    for (&(ci, fi), waits) in graph.nodes.iter().zip(waits) {
        units[ci].fns[fi].waits = waits;
    }
}

/// The functions whose waiting the calls as written can't settle: each doesn't
/// wait by the callees its calls name, but calls some function through a value,
/// and some unit's function of that name may wait. Each one's body is checked to
/// learn whose function it calls ([`settle`]).
pub fn open(units: &[UnitSig]) -> Vec<(usize, usize)> {
    let graph = Graph::of(units);
    let own = graph.own(units);
    let edges = |guess: bool| -> Vec<Vec<Call<()>>> {
        (0..graph.nodes.len())
            .map(|i| {
                let named = graph.named[i].iter().copied();
                let through = graph.through[i]
                    .iter()
                    .flat_map(|n| graph.any_named(units, n));
                match guess {
                    true => named.chain(through).map(Call::to).collect(),
                    false => named.map(Call::to).collect(),
                }
            })
            .collect()
    };
    let sure = summarize(own.clone(), &edges(false));
    let maybe = summarize(own, &edges(true));
    (0..graph.nodes.len())
        .filter(|&i| !sure[i])
        .filter(|&i| {
            (graph.through[i].iter())
                .flat_map(|n| graph.any_named(units, n))
                .any(|j| maybe[j])
        })
        .map(|i| graph.nodes[i])
        .collect()
}

/// The functions a checked body calls, by unit and function index: its own
/// unit's, a need's and another entity's unit's, through a handle too. A started
/// call runs alongside, so its function isn't one.
pub fn calls_in(body: &TypedBody) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    // `ExprKind::Start` is a start, not a call: only its arguments are looked into.
    walk(&body.stmts, &mut |n| {
        if let Node::Expr(e) = n
            && let ExprKind::Call { unit, func, .. } | ExprKind::RemoteCall { unit, func, .. } =
                &e.kind
        {
            out.push((usize::from(*unit), *func));
        }
        true
    });
    out.sort_unstable();
    out.dedup();
    out
}

/// Which functions of the mod wait ([`mark_waits`]), the open ones' calls read from
/// their checked bodies ([`open`]). `check` checks function `fi` of unit `ci` with
/// the signatures `units` has then, or gives `None` for one with no code to check;
/// it is called once for each open function, and never when none is open.
pub fn settle(
    units: &mut [UnitSig],
    mut check: impl FnMut(&[UnitSig], usize, usize) -> Option<TypedBody>,
) {
    mark_waits(units, &BTreeMap::new());
    let open = open(units);
    if open.is_empty() {
        return;
    }
    let checked: BTreeMap<(usize, usize), Vec<(usize, usize)>> = open
        .into_iter()
        .filter_map(|(ci, fi)| Some(((ci, fi), calls_in(&check(units, ci, fi)?))))
        .collect();
    mark_waits(units, &checked);
}

/// The mod's functions as one list, and the calls between them as written.
struct Graph {
    /// Each function, by unit and index.
    nodes: Vec<(usize, usize)>,
    /// Where each unit's functions start in `nodes`.
    first: Vec<usize>,
    /// Each function's calls whose callee the call names, as places in `nodes`.
    named: Vec<Vec<usize>>,
    /// Each function's calls through a value, by the function's name.
    through: Vec<Vec<String>>,
}

impl Graph {
    fn of(units: &[UnitSig]) -> Graph {
        let mut first = Vec::new();
        let mut nodes = Vec::new();
        for (ci, c) in units.iter().enumerate() {
            first.push(nodes.len());
            nodes.extend((0..c.fns.len()).map(|fi| (ci, fi)));
        }
        let mut g = Graph {
            nodes,
            first,
            named: Vec::new(),
            through: Vec::new(),
        };
        for &(ci, fi) in &g.nodes {
            let c = &units[ci];
            let (mut named, mut through) = (Vec::new(), Vec::new());
            for call in &c.fns[fi].calls {
                let target = match call {
                    CallTo::Own(_) => Some(ci),
                    CallTo::Named(n, _) => c
                        .need(n)
                        .and_then(|(_, nd)| {
                            (units.iter()).position(|x| x.is_attached() && x.name == nd.unit)
                        })
                        // Not a need: a unit by its name, called on another entity
                        // [M3; patina-1.0.md 166].
                        .or_else(|| units.iter().position(|x| x.is_attached() && x.name == *n)),
                    CallTo::Through(_) => None,
                };
                // Every function of that name there is one the call may run.
                match target {
                    Some(t) => named.extend(
                        (units[t].fns.iter().enumerate())
                            .filter(|(_, g)| g.name == call.name())
                            .map(|(gi, _)| g.first[t] + gi),
                    ),
                    None => through.push(call.name().to_string()),
                }
            }
            g.named.push(named);
            g.through.push(through);
        }
        g
    }

    /// Function `fi` of unit `ci`'s place in `nodes`.
    fn index(&self, ci: usize, fi: usize) -> Option<usize> {
        let at = self.first.get(ci)? + fi;
        (self.nodes.get(at) == Some(&(ci, fi))).then_some(at)
    }

    /// Every function named `name` of a unit on an entity: what a call of `name`
    /// through a handle may run.
    fn any_named<'a>(
        &'a self,
        units: &'a [UnitSig],
        name: &'a str,
    ) -> impl Iterator<Item = usize> + 'a {
        (units.iter().enumerate())
            .filter(|(_, c)| c.is_attached())
            .flat_map(move |(ci, c)| {
                (c.fns.iter().enumerate())
                    .filter(move |(_, f)| f.name == name)
                    .map(move |(fi, _)| self.first[ci] + fi)
            })
    }

    /// Each function's own `wait`.
    fn own(&self, units: &[UnitSig]) -> Vec<bool> {
        (self.nodes.iter())
            .map(|&(ci, fi)| units[ci].fns[fi].waits_itself)
            .collect()
    }
}

#[cfg(test)]
#[path = "../tests/src/waits_test.rs"]
mod tests;
