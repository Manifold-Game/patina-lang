//! What a [`super::Dialect`]'s body hooks see of the body being checked: [`BodyApi`],
//! a narrow view of the checker, and the host forms it is asked to check
//! ([`HostFormCall`], [`HostCall`]).
//!
//! A body hook never sees the checker's own state. It reads the body's unit, the
//! host and the mod through [`BodyApi`], and asks the checker for the few things a
//! host's rules need of it: to check an expression or a call's arguments, to build
//! the call of a host member, to report. Each of those is the checker's own path,
//! so what a host's form says of its arguments is what any call would say.

use std::any::Any;

use patina_syntax::ast;
use patina_syntax::{SyntaxNode, SyntaxToken, TextRange};

use crate::check::CheckCx;
use crate::diag::Diagnostic;
use crate::items::{Assets, Const, UnitSig};
use crate::prelude::{HostMember, HostPrelude};
use crate::thir::{Expr, LocalId, Stmt};
use crate::ty::Ty;

/// The checker's side of [`BodyApi`]: what it does for a host's body hooks. The
/// checker's state implements it; a host never names it.
pub(crate) trait BodyChecker {
    /// The mod's units, the host and the assets.
    fn check_cx(&self) -> CheckCx<'_>;
    /// The unit the body is of.
    fn unit(&self) -> &UnitSig;
    /// The event a handler hears; empty for a function.
    fn event(&self) -> &str;
    /// Report a diagnostic about the body.
    fn report(&mut self, d: Diagnostic);
    /// The host's per-body state ([`super::BodyStart::state`]).
    fn host_state(&mut self) -> &mut (dyn Any + Send);
    /// Check `e`, wanting `want` where that is known.
    fn expr(&mut self, e: ast::Expr<'_>, want: Option<Ty>) -> Expr;
    /// Check each argument for its own mistakes (a call already refused).
    fn args_alone(&mut self, args: &[ast::Arg<'_>]);
    /// Check arguments against parameters, by place and label, with defaults.
    fn args(
        &mut self,
        fname: &str,
        params: &[(String, Ty)],
        defaults: &[Option<Const>],
        args: &[ast::Arg<'_>],
        range: TextRange,
    ) -> Vec<Expr>;
    /// A checked value given where `want` is wanted: as that type, or reported.
    fn fit(
        &mut self,
        e: Expr,
        want: Ty,
        fname: &str,
        pname: &str,
        written: ast::Expr<'_>,
    ) -> Option<Expr>;
    /// The host member called with `args`, read as any host call is read.
    fn host_fn(&mut self, member: Box<HostMember>, args: &[ast::Arg<'_>]) -> Option<HostCall>;
    /// The call of a host member on `receiver`, its arguments checked.
    fn host_fn_end(
        &mut self,
        receiver: Box<Expr>,
        form: HostForm<'_>,
        f: HostCall,
        checked: Vec<Expr>,
    ) -> Expr;
    /// The mod's attached unit the code names `name`, by its index.
    fn unit_named(&self, name: &str) -> Option<usize>;
    /// `value` must carry `unit`: P0212 where it is known not to.
    fn must_carry(&mut self, value: &Expr, unit: &str, why: String);
    /// What a local was first given, when it was given a value.
    fn local_init(&self, id: LocalId) -> Option<&Expr>;
}

/// What the body hooks see of the body being checked (module docs).
pub struct BodyApi<'a> {
    ck: &'a mut dyn BodyChecker,
    finished: Option<Finished<'a>>,
}

/// What [`super::Dialect::finish_body`] sees beside the checker: the typed body.
struct Finished<'a> {
    params: &'a [LocalId],
    stmts: &'a [Stmt],
    code: Option<&'a SyntaxNode>,
    typed: bool,
}

impl<'a> BodyApi<'a> {
    /// The view of the body `ck` is checking.
    pub(crate) fn new(ck: &'a mut dyn BodyChecker) -> Self {
        BodyApi { ck, finished: None }
    }

    /// The view at the body's end: its parameters, typed statements and code, and
    /// whether it has no error so far (`typed`).
    pub(crate) fn finished(
        ck: &'a mut dyn BodyChecker,
        params: &'a [LocalId],
        stmts: &'a [Stmt],
        code: Option<&'a SyntaxNode>,
        typed: bool,
    ) -> Self {
        BodyApi {
            ck,
            finished: Some(Finished {
                params,
                stmts,
                code,
                typed,
            }),
        }
    }

    /// The unit the body is of.
    pub fn unit(&self) -> &UnitSig {
        self.ck.unit()
    }

    /// The mod's units, then the dependencies' public ones.
    pub fn units(&self) -> &[UnitSig] {
        self.ck.check_cx().components
    }

    /// The host's types, functions and words.
    pub fn prelude(&self) -> &HostPrelude {
        self.ck.check_cx().prelude
    }

    /// The assets the mod can name: its own and its dependencies'.
    pub fn assets(&self) -> &Assets {
        self.ck.check_cx().assets
    }

    /// The names messages spell types with.
    pub fn names(&self) -> CheckCx<'_> {
        self.ck.check_cx()
    }

    /// The event a handler hears (`catch_up`); empty for a function.
    pub fn event(&self) -> &str {
        self.ck.event()
    }

    /// The body's parameters, as locals (at [`super::Dialect::finish_body`]; empty
    /// before).
    pub fn params(&self) -> &[LocalId] {
        self.finished.as_ref().map_or(&[], |f| f.params)
    }

    /// The body's typed statements (at [`super::Dialect::finish_body`]; empty
    /// before).
    pub fn stmts(&self) -> &[Stmt] {
        self.finished.as_ref().map_or(&[], |f| f.stmts)
    }

    /// The body's code, for the text of a line it names (at
    /// [`super::Dialect::finish_body`]).
    pub fn code(&self) -> Option<&SyntaxNode> {
        self.finished.as_ref().and_then(|f| f.code)
    }

    /// Whether the body has no error so far: a flow rule over its code runs only
    /// on one that typed (at [`super::Dialect::finish_body`]).
    pub fn typed(&self) -> bool {
        self.finished.as_ref().is_some_and(|f| f.typed)
    }

    /// The host's state for the body ([`super::BodyStart::state`]), as the type it
    /// is.
    pub fn state<T: 'static>(&mut self) -> Option<&mut T> {
        self.ck.host_state().downcast_mut::<T>()
    }

    /// Report a diagnostic about the body.
    pub fn report(&mut self, d: Diagnostic) {
        self.ck.report(d);
    }

    /// Check expression `e`, wanting `want` where that is known: the typed
    /// expression, its mistakes reported.
    pub fn expr(&mut self, e: ast::Expr<'_>, want: Option<Ty>) -> Expr {
        self.ck.expr(e, want)
    }

    /// Check each of `args` for its own mistakes, as the arguments of a call
    /// already refused are.
    pub fn args_alone(&mut self, args: &[ast::Arg<'_>]) {
        self.ck.args_alone(args);
    }

    /// Check `args` against parameters `params` of a function called `fname`: the
    /// first bare, the rest by their labels, each left out taking its `defaults`
    /// entry. One checked value for each parameter.
    pub fn args(
        &mut self,
        fname: &str,
        params: &[(String, Ty)],
        defaults: &[Option<Const>],
        args: &[ast::Arg<'_>],
        range: TextRange,
    ) -> Vec<Expr> {
        self.ck.args(fname, params, defaults, args, range)
    }

    /// A checked value `e`, written as `written`, given to parameter `pname` of
    /// `fname`, which wants `want`: the value as that type, which is of no type
    /// ([`Ty::Error`]) when it doesn't fit (reported).
    pub fn fit(
        &mut self,
        e: Expr,
        want: Ty,
        fname: &str,
        pname: &str,
        written: ast::Expr<'_>,
    ) -> Option<Expr> {
        self.ck.fit(e, want, fname, pname, written)
    }

    /// The host member `member` called with `args`, read as the checker reads any
    /// host call (its own host's checks first): `None` when the call is a mistake
    /// (reported; its arguments checked alone).
    pub fn host_fn(&mut self, member: Box<HostMember>, args: &[ast::Arg<'_>]) -> Option<HostCall> {
        self.ck.host_fn(member, args)
    }

    /// The call of `f` on `receiver` with its checked arguments, written as `form`:
    /// the expression the call is, its failure handled as [`HostForm::handled`]
    /// says.
    pub fn host_call(
        &mut self,
        receiver: Box<Expr>,
        form: HostForm<'_>,
        f: HostCall,
        checked: Vec<Expr>,
    ) -> Expr {
        self.ck.host_fn_end(receiver, form, f, checked)
    }

    /// The mod's attached unit the code names `name` (by the name the mod holds a
    /// dependency's under), by its index in [`Self::units`].
    pub fn unit_named(&self, name: &str) -> Option<usize> {
        self.ck.unit_named(name)
    }

    /// `value` must carry unit `unit` (`why` says what needs it): P0212 where it is
    /// known not to, as a parameter's `with` asks.
    pub fn must_carry(&mut self, value: &Expr, unit: &str, why: String) {
        self.ck.must_carry(value, unit, why);
    }

    /// What local `id` was first given, when it was given a value.
    pub fn local_init(&self, id: LocalId) -> Option<&Expr> {
        self.ck.local_init(id)
    }
}

/// A host member called, as the checker reads its call: the member, and its
/// parameters with their defaults.
pub struct HostCall {
    pub(crate) member: Box<HostMember>,
    pub(crate) params: Vec<(String, Ty)>,
    pub(crate) defaults: Vec<Option<Const>>,
}

impl HostCall {
    /// A call of `member` whose arguments the host's form has checked itself: no
    /// parameters left to read.
    pub fn bare(member: Box<HostMember>) -> Self {
        HostCall {
            member,
            params: Vec::new(),
            defaults: Vec::new(),
        }
    }

    /// A member's parameters as a call reads them, each with its default: what
    /// [`BodyApi::args`] checks a call of it against.
    pub fn params_of(member: &HostMember) -> (Vec<(String, Ty)>, Vec<Option<Const>>) {
        (
            member
                .params
                .iter()
                .map(|p| (p.name.clone(), p.ty))
                .collect(),
            member.params.iter().map(|p| p.default.clone()).collect(),
        )
    }

    /// The member called.
    pub fn member(&self) -> &HostMember {
        &self.member
    }

    /// Its parameters: name and type.
    pub fn params(&self) -> &[(String, Ty)] {
        &self.params
    }

    /// What a call that leaves each parameter out gives it.
    pub fn defaults(&self) -> &[Option<Const>] {
        &self.defaults
    }
}

/// A call of a host form ([`patina_host::surface::SurfaceProfile::host_forms`]), as
/// [`super::Dialect::resolve`] is asked it ([`super::Query::HostForm`]).
pub struct HostFormCall<'a> {
    /// What it is called on.
    pub receiver: Box<Expr>,
    /// The host member it calls.
    pub member: Box<HostMember>,
    /// The call's arguments, as written.
    pub args: &'a [ast::Arg<'a>],
    /// The rest of the call: its name, where it is, how it is handled.
    pub form: HostForm<'a>,
}

/// Where a host form's call is and how it is handled, which building it
/// ([`BodyApi::host_call`]) needs.
#[derive(Clone, Copy)]
pub struct HostForm<'a> {
    /// The member's name as written.
    pub name: &'a SyntaxToken,
    /// The whole call.
    pub range: TextRange,
    /// Its failure is handled (`try`, `??`, `match`), so it may be a call that
    /// fails.
    pub handled: bool,
}
