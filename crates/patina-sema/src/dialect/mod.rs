//! A host's checker rules: the [`Dialect`] trait, and the data-only host's
//! ([`DataOnlyDialect`]).
//!
//! The checker knows the language: types, generics, traits, control flow, waits and
//! tasks, modules, events, unique values and what a function does
//! ([`crate::purity`], [`crate::access`]). A host adds its words in data, its
//! surface profile (`host.json`'s `surface`, [`crate::surface`]): the kinds of
//! declaration it has, their modifiers, its contexts and triggers. Most hosts need
//! nothing more. A host whose rules are too semantic for tables (a definition file
//! that must agree with the code, a flow analysis over the whole mod, a form of call
//! with its own checks) writes them as a `Dialect`, and hands it to the compiler
//! through its backend (`patina_backend::HostBackend::dialect`).
//!
//! # The hooks, by phase
//!
//! | Hook | When | What it sees |
//! |---|---|---|
//! | [`Dialect::item`] | each step of reading a declaration of a host kind | [`ItemApi`], [`ItemStep`] |
//! | [`Dialect::mod_signatures`] | once every file's items exist | [`ModSigs`] |
//! | [`Dialect::enter_body`] | a body's check starts | [`BodyHead`] |
//! | [`Dialect::resolve`] | a name, member or call: before the core's own reading, or where it found none | [`BodyApi`], [`Query`] |
//! | [`Dialect::place`] | an assignment to `base.field` | [`BodyApi`], [`PlaceAnswer`] |
//! | [`Dialect::wait_for`] | `wait e`, before the core reads `e` as an event | [`BodyApi`], [`WaitFor`] |
//! | [`Dialect::call_member`] | a host member's call, before its arguments are checked: the member it is, typed by what they name | [`BodyApi`], [`HostMember`](crate::prelude::HostMember) |
//! | [`Dialect::host_call`] | a host member's call, before and after its arguments are checked | [`BodyApi`], [`HostCallStep`] |
//! | [`Dialect::effect`] | the checker meets an effect it judges at the site | [`BodyApi`], [`EffectAtom`] |
//! | [`Dialect::finish_body`] | a body's check ends | [`BodyApi`] |
//! | [`Dialect::made_bodies`] | every body is checked | [`MadeIn`] |
//! | [`Dialect::mod_bodies`] | once over every checked body | [`ModBodies`], [`Summaries`] |
//! | [`Dialect::offers`] | an editor lists what code may write | [`UnitSig`](crate::UnitSig), [`Offer`] |
//! | [`Dialect::data_refs`] | an editor renames a unit or a member | [`Assets`](crate::items::Assets), [`DataRef`] |
//! | [`Dialect::value_marks`] | an editor colours a file of a checked mod | [`MarksIn`], [`MarkedValue`] |
//!
//! Every hook has a default that does nothing, so a host implements only the ones
//! its rules need. Hooks are called at the leaves of the checker, never inside its
//! recursive descent over expressions, so a host's rules cost the checker no stack.
//!
//! A host's rules never see the checker's own state. Each hook gets a narrow view
//! ([`ItemApi`], [`BodyApi`], [`ModSigs`], [`ModBodies`]) of what it may read and
//! change, and reports through it.
//!
//! # Codes
//!
//! A host declares every code its rules raise in its [`HostProfile`]. A code has one
//! owner: the core's are [`CORE_CODES`], and a host may not declare one of them
//! ([`check_codes`], asserted in debug builds when a front end takes a dialect).
//! Where a host's rule says what a core rule also says, it calls the core's
//! constructor ([`crate::diag::common`]), so the text has one source.
//!
//! # Writing one
//!
//! ```
//! use patina_sema::dialect::{CodeInfo, Dialect, HostProfile, ModBodies, ModOutputs, Summaries};
//! use patina_sema::Diagnostic;
//!
//! /// A host whose `on tick` handlers may not emit (P9001).
//! struct Quiet;
//!
//! static QUIET: HostProfile = HostProfile {
//!     name: "quiet",
//!     codes: &[CodeInfo { code: "P9001", summary: "A tick handler emits an event" }],
//!     borrows: &[],
//! };
//!
//! impl Dialect for Quiet {
//!     fn profile(&self) -> &HostProfile {
//!         &QUIET
//!     }
//!
//!     fn mod_bodies(&self, m: &ModBodies<'_>, _: &Summaries<'_>, out: &mut ModOutputs) {
//!         for b in m.bodies() {
//!             if b.body.event == "tick" {
//!                 patina_sema::thir::walk(&b.body.stmts, &mut |n| {
//!                     if let patina_sema::thir::Node::Stmt(patina_sema::thir::Stmt::Emit { range, .. }) = n {
//!                         out.diagnostics.push(
//!                             Diagnostic::error("P9001", *range, "a tick handler emits nothing")
//!                                 .in_file(b.file),
//!                         );
//!                     }
//!                     true
//!                 });
//!             }
//!         }
//!     }
//! }
//!
//! patina_sema::dialect::check_codes(&Quiet).unwrap();
//! ```

use std::any::Any;

use patina_syntax::TextRange;

mod api;
mod body;
mod codes;

pub(crate) use body::BodyChecker;
pub use body::{BodyApi, CallHow, HostCall, HostCallStep, HostForm, HostFormCall, WaitFor};

pub use api::{
    BodyHead, BodyIn, BodyStart, DataRef, EffectAtom, EffectSite, HandlerEffects, HandlerForm,
    HandlerHead, ItemApi, ItemStep, MadeIn, MarkedValue, MarksIn, ModBodies, ModOutputs, ModSigs,
    Offer, PlaceAnswer, Query, Summaries, ValueMark, Verdict, WaitStage,
};
pub use codes::{CORE_CODES, CodeInfo, check_codes};

/// What a dialect declares of itself.
#[derive(Clone, Copy, Debug)]
pub struct HostProfile {
    /// The host's name, as a message about its rules names it (`manifold`).
    pub name: &'static str,
    /// Every code the host's rules raise, with a line saying what it means. A code
    /// the core raises ([`CORE_CODES`]) is never one of them.
    pub codes: &'static [CodeInfo],
    /// The core's codes the host's rules raise too: a host's case of a core rule
    /// (Manifold's brain hook that must compute only is P0491, as a struct's
    /// function is). The code stays the core's, and the error index explains both.
    pub borrows: &'static [&'static str],
}

/// What a dialect keeps of one mod from one build to the next
/// ([`Dialect::new_memory`]): a front end holds it, and hands it to
/// [`Dialect::mod_signatures`] at each build. Manifold keeps the members its brain
/// files named, so that taking one away is the script's error too.
pub type DialectMemory = Box<dyn Any + Send + Sync>;

/// A host's checker rules, beyond what its surface profile says in data (module
/// docs). Every hook but [`Dialect::profile`] has a default that does nothing.
pub trait Dialect: Send + Sync {
    /// The host's name and the codes its rules raise.
    fn profile(&self) -> &HostProfile;

    /// A fresh [`DialectMemory`] for a mod no build has seen.
    fn new_memory(&self) -> DialectMemory {
        Box::new(())
    }

    /// One declaration of a host kind, at each step of the core's reading of it
    /// ([`ItemStep`]): join a definition file and keep the kind's data
    /// ([`crate::UnitSig::ext`]) at its head, refuse a member or a handler the kind
    /// doesn't take, check a var or a handler the core has read, check the whole unit
    /// when it is done. Whether the core reads on: `false` drops the declaration at
    /// its head and refuses a member or a handler; at every other step it is
    /// ignored. The default reads everything and keeps nothing.
    #[inline(never)]
    fn item(&self, cx: &mut ItemApi<'_, '_>, step: ItemStep<'_, '_>) -> bool {
        let _ = (cx, step);
        true
    }

    /// Once every file's items exist: rules over the whole mod's signatures, which
    /// may fill in what each unit learns from the others or from the mod's assets
    /// (Manifold's gizmos find their units; its brain files are checked against
    /// the scripts, and each unit learns its brains). Diagnostics go to `out`,
    /// each in its file.
    #[inline(never)]
    fn mod_signatures(&self, m: &mut ModSigs<'_>, out: &mut Vec<crate::Diagnostic>) {
        let _ = (m, out);
    }

    /// A body's check starts: the context it runs in and the host's own state for
    /// it, which the body's other hooks read back through [`BodyApi::state`].
    #[inline(never)]
    fn enter_body(&self, head: &BodyHead<'_>) -> BodyStart {
        let _ = head;
        BodyStart::default()
    }

    /// A name the code reads without declaring it ([`Query::Name`], asked before the
    /// kind's receivers and the core's "unknown name"), a member of a typed value
    /// ([`Query::Member`], asked before the core's own lookup), a call of a host form
    /// ([`Query::HostForm`]: a host member the profile's `host_forms` lists, whose
    /// call the host checks itself), or a member none has ([`Query::Missing`]): the
    /// typed expression it is, or `None` for the core's. A dialect answers every host
    /// form its profile lists: the core makes one it leaves of no type, unreported.
    #[inline(never)]
    fn resolve(&self, cx: &mut BodyApi<'_>, q: Query<'_>) -> Option<crate::thir::Expr> {
        let _ = (cx, q);
        None
    }

    /// An assignment to `base.field` (`block.stage = 1`), before the core reads the
    /// place: a place of the host's own ([`crate::thir::HostPlace`]), a refusal the
    /// host said why of, or [`PlaceAnswer::Pass`] for the core's.
    #[inline(never)]
    fn place(
        &self,
        cx: &mut BodyApi<'_>,
        base: patina_syntax::ast::Expr<'_>,
        field: &patina_syntax::SyntaxToken,
        range: TextRange,
    ) -> PlaceAnswer {
        let _ = (cx, base, field, range);
        PlaceAnswer::Pass
    }

    /// `wait e` where `e` is no time, condition or race, before the core reads it as
    /// an event: the whole wait, when the host's rules read it, or `None` for the
    /// core's. A host's job is waited so ([`crate::thir::WaitKind::Job`]): the
    /// dialect checks the call and builds the wait (Manifold's world edits,
    /// `wait world.fill(area, with: @kind)`). The core has already said whether the
    /// code may wait here.
    #[inline(never)]
    fn wait_for(&self, cx: &mut BodyApi<'_>, wait: WaitFor<'_>) -> Option<crate::thir::Expr> {
        let _ = (cx, wait);
        None
    }

    /// The member a call of host member `member` with `args` is, before its
    /// arguments are checked: `member` itself, or the same member typed by what its
    /// arguments name (Manifold's `world.block_at(p, as: @base:farmland)`, typed by
    /// that block type's data, a [`crate::Ty::Keyed`]). `None` when the call is a
    /// mistake, reported here: its arguments are then checked alone.
    #[inline(never)]
    fn call_member(
        &self,
        cx: &mut BodyApi<'_>,
        member: Box<crate::prelude::HostMember>,
        args: &[patina_syntax::ast::Arg<'_>],
    ) -> Option<Box<crate::prelude::HostMember>> {
        let _ = (cx, args);
        Some(member)
    }

    /// A call of a host member, at each [`HostCallStep`]: before its arguments are
    /// checked (a rule about how one is written), and once they are, before the
    /// call is built, where [`Verdict::Refused`] (said why) leaves the call of no
    /// type (Manifold's editor code: a brush changes the world only through its
    /// stroke). The answer before the arguments is not read.
    #[inline(never)]
    fn host_call(&self, cx: &mut BodyApi<'_>, step: HostCallStep<'_>) -> Verdict {
        let _ = (cx, step);
        Verdict::Pass
    }

    /// How a message names the list `e` is, where the host has a name for it
    /// (Manifold's "the roll", for the stacks `Loot.roll(table)` gives): a loop
    /// over unique values that waits says whose they are. `None` says "its list".
    fn list_named(
        &self,
        prelude: &crate::prelude::HostPrelude,
        e: &crate::thir::Expr,
    ) -> Option<&'static str> {
        let _ = (prelude, e);
        None
    }

    /// What an editor's hover says of a host node of type `ty` in unit `unit`'s
    /// code: its signature and its docs, each if the host has one to say. `assets`
    /// are the mod's, and `names` spells types as the editor shows them.
    #[inline(never)]
    fn describe(
        &self,
        node: &crate::thir::HostExpr,
        ty: crate::ty::Ty,
        unit: &crate::items::UnitSig,
        assets: &crate::items::Assets,
        names: &dyn crate::ty::Names,
    ) -> (Option<String>, Option<String>) {
        let _ = (node, ty, unit, assets, names);
        (None, None)
    }

    /// An effect the checker judges where it is written (a wait, an assignment, an
    /// `emit`, a host call, a context block: [`EffectAtom`]), after the profile's
    /// side table refused nothing: [`Verdict::Refused`] when the host said why it
    /// can't stand there, and the core says nothing more of it.
    #[inline(never)]
    fn effect(&self, cx: &mut BodyApi<'_>, atom: &EffectAtom<'_>, at: TextRange) -> Verdict {
        let _ = (cx, atom, at);
        Verdict::Pass
    }

    /// A body's code is checked, before the core's unique-value pass: the run the
    /// host wraps a handler form's code in (Manifold's timers), which may change
    /// `stmts`, and per-body rules over the typed code (Manifold's handlers that
    /// use what only players have [F2], and block properties kept in range [B2]).
    /// A flow rule's finding is said with [`BodyApi::report_finding`].
    #[inline(never)]
    fn finish_body(&self, cx: &mut BodyApi<'_>, stmts: &mut Vec<crate::thir::Stmt>) {
        let _ = (cx, stmts);
    }

    /// Every body is checked: the bodies the host's rules make of them, each with
    /// its unit and which body of it it is (Manifold's getters for what a brain names
    /// [H2], and the world check a block timer's code opens with [B4]). They are
    /// lowered and linked with the mod's own, and every later pass sees them.
    #[inline(never)]
    fn made_bodies(&self, m: &MadeIn<'_>) -> Vec<(usize, crate::BodyRef, crate::TypedBody)> {
        let _ = m;
        Vec::new()
    }

    /// Once over every checked body of the mod, with the core's summaries of what
    /// each does: whole-mod rules over code (Manifold's predicted, client and editor
    /// code, request values, brain hooks, permissions), and what the host's backend
    /// reads of them (effect sites), and the surface marks of the mod's functions
    /// ([`ModOutputs::marks`]).
    #[inline(never)]
    fn mod_bodies(&self, m: &ModBodies<'_>, sums: &Summaries<'_>, out: &mut ModOutputs) {
        let _ = (m, sums, out);
    }

    /// Whether an editor's completion offers `offer` in code of unit `code` (`None`
    /// for a struct's or a file's functions): `false` for what the host's rules would
    /// refuse there, so an editor never suggests an error (Manifold's editor code
    /// calls only what the editor's sandbox has, and a gizmo reads no vars). For a
    /// [`Offer::Var`] or an [`Offer::Setting`], `code` is the unit whose members are
    /// listed. The checker doesn't ask: its own rules refuse what was written. The
    /// default offers everything.
    fn offers(&self, code: Option<&crate::UnitSig>, offer: Offer<'_>) -> bool {
        let _ = (code, offer);
        true
    }

    /// Every place the mod's own data files name a member of one of its units, which
    /// an editor's rename of the member, or of its unit, follows into (Manifold's brain
    /// files' `Script("Magpie.shininess")`, read into its asset data). `assets` are the
    /// mod's. The core resolves each name as the editor does a member's: the unit it
    /// writes, or the one unit of the mod with a member of a bare name. The default
    /// names none.
    fn data_refs(&self, assets: &crate::items::Assets) -> Vec<DataRef> {
        let _ = assets;
        Vec::new()
    }

    /// The values of the mod's code the host's own rules mark ([`ValueMark`]), which
    /// an editor shows beside the core's (`spent`): Manifold marks each use of a
    /// request's value from a player's screen until it is compared with something
    /// [A7]. Asked when an editor colours a file, never by the build. The default
    /// marks none.
    fn value_marks(&self, m: &MarksIn<'_>) -> Vec<MarkedValue> {
        let _ = m;
        Vec::new()
    }

    /// What a unit of a per-handle kind needs (`need Shelf` in a block): the host
    /// keeps the handle's state, so it says where a need is kept and what it may be.
    /// `held` is the mod's own attached unit the need names, if it names one. `Some`
    /// takes the need, with what is wrong with it, and the core checks it no further;
    /// the default takes none, and the core checks it as any unit's need.
    #[inline(never)]
    fn handle_need(
        &self,
        prelude: &crate::HostPrelude,
        unit: &crate::UnitSig,
        need: &crate::items::NeedSig,
        held: Option<&crate::UnitSig>,
    ) -> Option<Vec<crate::Diagnostic>> {
        let _ = (prelude, unit, need, held);
        None
    }

    /// The type key of the mod's per-handle unit `name`, from the host's data
    /// `assets` (Manifold's block definition whose name is the block's): the key its
    /// `pub` surface names it by ([`crate::interface::HANDLE_KEY`]), which a dependent
    /// asks a found unit by [X5]. `None`, the default, names none.
    fn handle_key(&self, assets: &crate::items::Assets, name: &str) -> Option<String> {
        let _ = (assets, name);
        None
    }
}

/// The dialect of a host with no rules beyond its surface profile: every hook does
/// nothing. A data-only host is a complete host.
#[derive(Clone, Copy, Debug, Default)]
pub struct DataOnlyDialect;

static DATA_ONLY: HostProfile = HostProfile {
    name: "data-only",
    codes: &[],
    borrows: &[],
};

impl Dialect for DataOnlyDialect {
    fn profile(&self) -> &HostProfile {
        &DATA_ONLY
    }

    /// A timer's interval is one the core works out: such a host is told how long it
    /// is, and has no code of its own to ask it with [T5].
    fn item(&self, cx: &mut ItemApi<'_, '_>, step: ItemStep<'_, '_>) -> bool {
        if let ItemStep::Timer { handler, sig } = &step
            && sig.interval.is_none()
            && let Some(how_often) = handler.interval()
        {
            let written = how_often.0.text();
            cx.report(crate::diag::common::no_interval(
                how_often.range(),
                written.trim(),
            ));
        }
        true
    }
}

/// The data-only dialect, for a front end with no host's rules.
pub fn data_only() -> &'static dyn Dialect {
    static D: DataOnlyDialect = DataOnlyDialect;
    &D
}
