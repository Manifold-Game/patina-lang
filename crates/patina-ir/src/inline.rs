//! A host's own code, written in place while a body is lowered.
//!
//! A host node ([`patina_sema::thir::HostExpr`]) whose lowering is
//! [`patina_sema::thir::NodeLowering::Inline`] is worked out where it stands, from
//! its args' values, by code its host's backend writes: no call, no op for a later
//! pass. It is for what is computed from values the core lays out but only the host
//! reads, such as where a found unit of a per-handle kind is (Manifold reads a
//! block's centre from the cell a wide thing keeps).
//!
//! The backend gives its lowering through the names lowering reads
//! ([`crate::lower::Names::inline`], filled by `HostBackend::fill_names`). The code
//! it writes goes through a [`Builder`], the lowerer's own, so it takes temporaries
//! as any lowered code does.
//!
//! ```
//! use patina_ir::inline::{Builder, HostInline, InlineLowering};
//! use patina_ir::{BinOp, Expr, Operand, ValTy};
//! use patina_sema::thir::HostExpr;
//! use patina_sema::Ty;
//!
//! /// Doubles its one value.
//! struct Doubling;
//!
//! impl InlineLowering for Doubling {
//!     fn name(&self) -> &'static str {
//!         "doubling"
//!     }
//!     fn lower(
//!         &self,
//!         _node: &HostExpr,
//!         args: &[Operand],
//!         _ty: Ty,
//!         b: &mut dyn Builder,
//!     ) -> Option<Vec<Operand>> {
//!         let x = args.first()?.clone();
//!         Some(vec![b.set(ValTy::I64, Expr::Bin(BinOp::Add, ValTy::I64, x.clone(), x))])
//!     }
//! }
//!
//! static DOUBLING: Doubling = Doubling;
//! let inline = HostInline::new(&DOUBLING);
//! assert_eq!(inline.name(), Some("doubling"));
//! ```

use crate::{Expr, Operand, ValTy};
use patina_sema::Ty;
use patina_sema::thir::HostExpr;

/// What lowering lends a host's [`InlineLowering`] to write code with.
pub trait Builder {
    /// A new temporary of type `ty` set to `e`, as an operand.
    fn set(&mut self, ty: ValTy, e: Expr) -> Operand;
}

/// A host backend's code for its [`patina_sema::thir::NodeLowering::Inline`]
/// nodes, written where each stands.
pub trait InlineLowering: Sync {
    /// What it is called: two lowerings by one name lower alike, so a cache of
    /// lowered bodies keys on it.
    fn name(&self) -> &'static str;

    /// The values of `node`, whose args' values are `args`, as a value of type
    /// `ty`, written through `b`; `None` for a node it doesn't lower, which then
    /// traps.
    fn lower(
        &self,
        node: &HostExpr,
        args: &[Operand],
        ty: Ty,
        b: &mut dyn Builder,
    ) -> Option<Vec<Operand>>;
}

/// The [`InlineLowering`] a backend gives, if any ([`crate::lower::Names::inline`]).
/// Compared and hashed by its name.
#[derive(Clone, Copy, Default)]
pub struct HostInline(Option<&'static dyn InlineLowering>);

impl HostInline {
    /// The backend's lowering `l`.
    pub fn new(l: &'static dyn InlineLowering) -> Self {
        HostInline(Some(l))
    }

    /// Its name, when there is one.
    pub fn name(&self) -> Option<&'static str> {
        self.0.map(|l| l.name())
    }

    /// The lowering, when there is one.
    pub fn get(&self) -> Option<&'static dyn InlineLowering> {
        self.0
    }
}

impl std::fmt::Debug for HostInline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HostInline({:?})", self.name())
    }
}

impl PartialEq for HostInline {
    fn eq(&self, other: &Self) -> bool {
        self.name() == other.name()
    }
}

impl Eq for HostInline {}

impl std::hash::Hash for HostInline {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.name().hash(state);
    }
}
