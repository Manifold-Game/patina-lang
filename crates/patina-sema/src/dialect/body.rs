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

use crate::check::{CheckCx, How};
use crate::diag::Diagnostic;
use crate::items::{Assets, Const, UnitSig};
use crate::prelude::{HostMember, HostPrelude};
use crate::thir::{BodyKind, Expr, Local, LocalId};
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
    /// What kind of body it is.
    fn kind(&self) -> BodyKind;
    /// The body is an `on every` timer's code [T5].
    fn timer(&self) -> bool;
    /// The body is a handler's code that waits, checked as its function [M2].
    fn handler_fn(&self) -> bool;
    /// `name` is a local in scope where the checker is.
    fn is_local(&self, name: &str) -> bool;
    /// The statement being checked, its line end included.
    fn stmt_range(&self) -> TextRange;
    /// The code being checked is inside a context block.
    fn in_context(&self) -> bool;
    /// Whether the body has no error so far.
    fn typed(&self) -> bool;
    /// Report a diagnostic about the body.
    fn report(&mut self, d: Diagnostic);
    /// Report a flow rule's finding, which doesn't keep the core's own flow rule
    /// from the body.
    fn report_finding(&mut self, d: Diagnostic);
    /// The host's per-body state ([`super::BodyStart::state`]).
    fn host_state(&mut self) -> &mut (dyn Any + Send);
    /// The mod a member being looked up was named by (`thing.block?.beltworks.Conveyor`),
    /// taken: it qualifies only the one member [X1].
    fn take_member_mod(&mut self) -> Option<String>;
    /// Check `e`, wanting `want` where that is known.
    fn expr(&mut self, e: ast::Expr<'_>, want: Option<Ty>) -> Expr;
    /// Check `e` as [`Self::expr`] does, where a count of ticks (`20t`) is a time
    /// the host keeps, which nothing in the code reads.
    fn expr_ticks(&mut self, e: ast::Expr<'_>, want: Option<Ty>) -> Expr;
    /// Check `e`, wanting nothing known, where a call that can fail is handled.
    fn expr_handled(&mut self, e: ast::Expr<'_>) -> Expr;
    /// `e`, a call that can fail, stands where nothing handles it: P0703 if it can.
    fn unhandled(&mut self, e: &Expr, fname: &str);
    /// A wait's source text, as its site is named [M4].
    fn wait_site(&self, w: ast::WaitExpr<'_>) -> String;
    /// The unit's setting a checked value comes from, by its index.
    fn blame_setting(&self, e: &Expr) -> Option<usize>;
    /// The body's local `id`.
    fn local(&self, id: LocalId) -> &Local;
    /// The handler's parameter `e` is, when it is a carrier no type narrows.
    fn unfiltered_param(&self, e: &Expr) -> Option<LocalId>;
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
    /// Where a host's rule said an error a later one would only repeat.
    fn quiet(&self) -> Option<TextRange>;
    /// Set where a later error would only repeat one a host's rule said.
    fn set_quiet(&mut self, at: Option<TextRange>);
    /// A call of unit `unit`'s function `name` on another carrier, `receiver`.
    fn remote_call(
        &mut self,
        receiver: Expr,
        unit: usize,
        name: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
        how: How,
    ) -> Expr;
    /// Whether host member `member`, called at `at`, is one the host doesn't have
    /// yet: why, warned of (P0905).
    fn missing(&mut self, member: &HostMember, at: TextRange) -> Option<String>;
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

/// What [`super::Dialect::finish_body`] sees beside the checker and the
/// statements.
struct Finished<'a> {
    params: &'a [LocalId],
    code: Option<&'a SyntaxNode>,
    timer: Option<ast::Handler<'a>>,
}

impl<'a> BodyApi<'a> {
    /// The view of the body `ck` is checking.
    pub(crate) fn new(ck: &'a mut dyn BodyChecker) -> Self {
        BodyApi { ck, finished: None }
    }

    /// The view at the body's end: its parameters, its code, and the handler whose
    /// timer it is the code of, if it is a timer's.
    pub(crate) fn finished(
        ck: &'a mut dyn BodyChecker,
        params: &'a [LocalId],
        code: Option<&'a SyntaxNode>,
        timer: Option<ast::Handler<'a>>,
    ) -> Self {
        BodyApi {
            ck,
            finished: Some(Finished {
                params,
                code,
                timer,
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

    /// The body's code, for the text of a line it names (at
    /// [`super::Dialect::finish_body`]).
    pub fn code(&self) -> Option<&SyntaxNode> {
        self.finished.as_ref().and_then(|f| f.code)
    }

    /// The `on every` handler whose timer the body is the code of (at
    /// [`super::Dialect::finish_body`]): the run a host wraps the code in reads
    /// its interval [T5].
    pub fn timer_handler(&self) -> Option<ast::Handler<'a>> {
        self.finished.as_ref().and_then(|f| f.timer)
    }

    /// Whether the body has no error so far: a flow rule over its code runs only
    /// on one that typed.
    pub fn typed(&self) -> bool {
        self.ck.typed()
    }

    /// What kind of body it is.
    pub fn kind(&self) -> BodyKind {
        self.ck.kind()
    }

    /// Whether the body is an `on every` timer's code [T5].
    pub fn is_timer(&self) -> bool {
        self.ck.timer()
    }

    /// Whether the body is a handler's code that waits, checked as the function it
    /// runs as [M2].
    pub fn is_handler_fn(&self) -> bool {
        self.ck.handler_fn()
    }

    /// The statement being checked, its line end included: what a fix that takes
    /// the statement out replaces.
    pub fn stmt_range(&self) -> TextRange {
        self.ck.stmt_range()
    }

    /// Whether the code being checked is inside a context block (`server { }`).
    pub fn in_context(&self) -> bool {
        self.ck.in_context()
    }

    /// Whether `name` is a local in scope where the checker is: a name the code
    /// declared, which hides any of the host's.
    pub fn is_local(&self, name: &str) -> bool {
        self.ck.is_local(name)
    }

    /// The body's local `id`: its name, type and where it is declared.
    pub fn local(&self, id: LocalId) -> &Local {
        self.ck.local(id)
    }

    /// The handler's parameter `e` names, when it is a carrier no type narrows
    /// (`on use(by: Entity)`'s `by`, read as written).
    pub fn unfiltered_param(&self, e: &Expr) -> Option<LocalId> {
        self.ck.unfiltered_param(e)
    }

    /// The unit's setting checked value `e` comes from, by its index, when it does.
    pub fn blame_setting(&self, e: &Expr) -> Option<usize> {
        self.ck.blame_setting(e)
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

    /// Report a finding of a flow rule over a body that typed. It is said as any
    /// diagnostic is, but the body still counts as typed for the core's own flow
    /// rule (unique values [A6]): each flow rule's findings are its own.
    pub fn report_finding(&mut self, d: Diagnostic) {
        self.ck.report_finding(d);
    }

    /// The mod the member a [`super::Query::Member`] asks of was named by, when it
    /// was (`thing.block?.beltworks.Conveyor`: `beltworks`), taken: it qualifies
    /// that member alone [X1]. A dialect that answers the member takes it; one that
    /// doesn't leaves it for the core.
    pub fn take_member_mod(&mut self) -> Option<String> {
        self.ck.take_member_mod()
    }

    /// Check expression `e`, wanting `want` where that is known: the typed
    /// expression, its mistakes reported.
    pub fn expr(&mut self, e: ast::Expr<'_>, want: Option<Ty>) -> Expr {
        self.ck.expr(e, want)
    }

    /// Check expression `e` as [`Self::expr`] does, where a count of ticks (`20t`)
    /// is a time the host keeps and nothing in the code reads (a time zero): the
    /// interval of a timer the host runs itself.
    pub fn expr_ticks(&mut self, e: ast::Expr<'_>, want: Option<Ty>) -> Expr {
        self.ck.expr_ticks(e, want)
    }

    /// Check expression `e`, wanting nothing known, where a call that can fail is
    /// handled (the call a host's wait waits for, whose failure the wait gives).
    pub fn expr_handled(&mut self, e: ast::Expr<'_>) -> Expr {
        self.ck.expr_handled(e)
    }

    /// `e`, a call or a wait that can fail, stands where nothing handles it, called
    /// `fname` in the message: the core's P0703 when it can fail.
    pub fn unhandled(&mut self, e: &Expr, fname: &str) {
        self.ck.unhandled(e, fname);
    }

    /// The name the core gives the site of wait `w` (its source text, spaces
    /// collapsed): what a [`crate::thir::Wait`] a host builds carries [M4].
    pub fn wait_site(&self, w: ast::WaitExpr<'_>) -> String {
        self.ck.wait_site(w)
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

    /// A call of unit `unit`'s function `name` (by its index in [`Self::units`]) on
    /// `receiver`, a carrier other than the body's, with `args` as written: the
    /// core's call of another carrier's unit, written as `how` says (Manifold's
    /// `realm.report(player, …)`, on the carrier of the player's realm).
    pub fn remote_call(
        &mut self,
        receiver: Expr,
        unit: usize,
        name: &SyntaxToken,
        args: &[ast::Arg<'_>],
        range: TextRange,
        how: CallHow,
    ) -> Expr {
        self.ck
            .remote_call(receiver, unit, name, args, range, how.0)
    }

    /// Whether host member `member`, called at `at`, is one the host has declared
    /// but doesn't run yet: why, which the call carries (its `missing`), warned of
    /// at `at` (P0905). `None` for a member the host runs.
    pub fn missing(&mut self, member: &HostMember, at: TextRange) -> Option<String> {
        self.ck.missing(member, at)
    }

    /// Where a host's rule has said an error that a later one there would only
    /// repeat ([`Self::set_quiet`]), if anywhere.
    pub fn quiet(&self) -> Option<TextRange> {
        self.ck.quiet()
    }

    /// Say that an error at `at` is said already: the core drops a later error of
    /// the body at that range (Manifold's handle `sets:` naming a var, s3, is not
    /// also a type mismatch [E5]). `None` forgets it.
    pub fn set_quiet(&mut self, at: Option<TextRange>) {
        self.ck.set_quiet(at);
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

/// A wait the core asks a host's dialect about ([`super::Dialect::wait_for`]):
/// `wait <what>`, where `what` is no time, condition or race.
pub struct WaitFor<'a> {
    /// What is waited for, as written.
    pub what: ast::Expr<'a>,
    /// The whole wait, as written: [`BodyApi::wait_site`] names its site.
    pub wait: ast::WaitExpr<'a>,
    /// The whole wait expression.
    pub range: TextRange,
    /// What the wait gives is handled where it stands (`??`, `match`), so a wait
    /// that can fail may stand there.
    pub handled: bool,
}

/// How a call is written where it stands (handled, started, a statement), as the
/// core reads it: a host's rule hands it back to the core's own call
/// ([`BodyApi::remote_call`]).
#[derive(Clone, Copy)]
pub struct CallHow(pub(crate) How);

impl CallHow {
    /// The call's failure is handled (`try`, `??`, `match`).
    pub fn handled(&self) -> bool {
        self.0.handled
    }
}

/// Where the core is in checking a call of a host member, at each call of
/// [`super::Dialect::host_call`].
pub enum HostCallStep<'a> {
    /// Before the arguments are checked: the member, and the arguments as written
    /// (a rule about how one is written, said before its type is).
    Before {
        member: &'a HostMember,
        args: &'a [ast::Arg<'a>],
    },
    /// The arguments are checked, and the call is about to be built: what it is
    /// called on, the member, the checked arguments, and where the member's name
    /// is written. A refusal leaves the call of no type.
    Checked {
        receiver: &'a Expr,
        member: &'a HostMember,
        args: &'a [Expr],
        at: TextRange,
    },
}
