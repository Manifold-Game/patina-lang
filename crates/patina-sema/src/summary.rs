//! The effect-summary engine: what each function does, closed over the calls the
//! mod's functions make to each other.
//!
//! Many questions about a function are questions about everything it reaches: does
//! it wait, does it only compute, what does it read and change, what does it do that
//! a predicted handler can't. Each is answered the same way. A pass works out a
//! *summary* of each function's own body, and the engine folds each callee's summary
//! into its callers until nothing changes, calls that come back round included.
//!
//! A pass says what a summary is by implementing [`Lattice`], and calls
//! [`summarize`] with one starting summary per function and the calls each makes:
//!
//! ```
//! use patina_sema::summary::{Call, summarize};
//!
//! // `waits` of three functions: 0 waits itself, 1 calls 0, 2 calls 1.
//! let own = vec![true, false, false];
//! let calls = vec![vec![], vec![Call::to(0)], vec![Call::to(1)]];
//! assert_eq!(summarize(own, &calls), vec![true, true, true]);
//! ```
//!
//! The order is fixed: the functions in the order given, each one's calls in the
//! order given, folded in place, round after round until a round changes nothing.
//! A summary that keeps the first thing it is told (the first reason a function is
//! refused, with the call that led there) is therefore deterministic, and the same
//! on every build.
//!
//! A host's checker rules ([`crate::dialect::Dialect`]) use the engine for their own
//! summaries; the core's are which functions wait ([`crate::items::mark_waits`]),
//! which only compute ([`crate::purity`]), and what each touches
//! ([`crate::access`]).

/// A function's summary, as a pass defines it: what folding a callee's summary into
/// a caller's does.
pub trait Lattice: Clone {
    /// What a call carries besides its callee: where it is, what it passes, which
    /// way it reaches the callee. `()` for a summary that needs nothing of the call.
    type Edge;

    /// Fold `callee`'s summary into this one, through `edge`. `callee` is `None` for
    /// a call of a function the mod has no summary of (another mod's, one with no
    /// body here). Returns whether this summary changed: the engine stops when no
    /// fold of a round changes anything, so a fold must only grow a summary.
    fn absorb(&mut self, callee: Option<&Self>, edge: &Self::Edge) -> bool;
}

/// One call a function makes: the callee's place in the list given to
/// [`summarize`], and what the call carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call<E> {
    /// The callee, by its place among the summaries; `None` for a function with no
    /// summary.
    pub callee: Option<usize>,
    /// What the call carries ([`Lattice::Edge`]).
    pub edge: E,
}

impl Call<()> {
    /// A call of function `callee` that carries nothing.
    pub fn to(callee: usize) -> Self {
        Call {
            callee: Some(callee),
            edge: (),
        }
    }
}

/// Each function's summary, closed over the calls between them: `own[i]` is what
/// function `i`'s body does itself, `calls[i]` the calls it makes. Folds run in
/// place, in order (module docs), until a round changes nothing.
pub fn summarize<L: Lattice>(own: Vec<L>, calls: &[Vec<Call<L::Edge>>]) -> Vec<L> {
    summarize_by(own, calls, L::absorb)
}

/// [`summarize`] with the fold given as a function: for a summary whose fold needs
/// what the pass knows besides the call (the mod's components, its prelude), and
/// for a pass with more than one kind of summary of the same functions.
pub fn summarize_by<L: Clone, E>(
    own: Vec<L>,
    calls: &[Vec<Call<E>>],
    mut absorb: impl FnMut(&mut L, Option<&L>, &E) -> bool,
) -> Vec<L> {
    let mut sums = own;
    loop {
        let mut changed = false;
        for (i, out) in calls.iter().enumerate().take(sums.len()) {
            for call in out {
                let callee = call.callee.and_then(|j| sums.get(j)).cloned();
                changed |= absorb(&mut sums[i], callee.as_ref(), &call.edge);
            }
        }
        if !changed {
            return sums;
        }
    }
}

/// "Does something", closed over calls: a function does it when its own body does,
/// or when a function it calls does.
impl Lattice for bool {
    type Edge = ();

    fn absorb(&mut self, callee: Option<&bool>, _: &()) -> bool {
        let grows = !*self && callee == Some(&true);
        *self |= grows;
        grows
    }
}

#[cfg(test)]
#[path = "../tests/src/summary_test.rs"]
mod tests;
