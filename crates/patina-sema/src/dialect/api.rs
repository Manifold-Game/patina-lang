//! What a [`super::Dialect`]'s hooks see: narrow views of the mod and of the body
//! being checked, and what they hand back.

use std::collections::BTreeMap;

use patina_syntax::ast::{self, Member};
use patina_syntax::{SyntaxNode, SyntaxToken, TextRange};

use super::DialectMemory;
use crate::BodyRef;
use crate::access::Access;
use crate::data::ScriptUse;
use crate::diag::Diagnostic;
use crate::interface::DepFn;
use crate::items::{Assets, FnSig, HandlerSig, ItemCx, Predictable, UnitSig};
use crate::prelude::HostPrelude;
use crate::purity::Purity;
use crate::thir::{BodyKind, LocalId, Stmt, TypedBody};

// ---- Items ----------------------------------------------------------------------

/// What [`super::Dialect::item`] sees of one declaration of a host kind as the core
/// reads it: the item stage's view of the host and the mod ([`ItemCx`]), the
/// declaration's syntax, the unit signature read so far (which the hook may fill in,
/// its [`UnitSig::ext`] above all), and the traits it says it offers, as written.
pub struct ItemApi<'a, 't> {
    cx: &'a ItemCx<'a>,
    item: ast::KindItem<'t>,
    unit: &'a mut UnitSig,
    traits: &'a mut Vec<&'t SyntaxToken>,
    diagnostics: &'a mut Vec<Diagnostic>,
}

impl<'a, 't> ItemApi<'a, 't> {
    /// The view of declaration `item`, read so far as `unit`, with the traits it
    /// offers as written (empty past [`ItemStep::Head`]).
    pub fn new(
        cx: &'a ItemCx<'a>,
        item: ast::KindItem<'t>,
        unit: &'a mut UnitSig,
        traits: &'a mut Vec<&'t SyntaxToken>,
        diagnostics: &'a mut Vec<Diagnostic>,
    ) -> Self {
        ItemApi {
            cx,
            item,
            unit,
            traits,
            diagnostics,
        }
    }

    /// The item stage's view: the host's prelude and words, the mod's assets, the
    /// file's text.
    pub fn cx(&self) -> &'a ItemCx<'a> {
        self.cx
    }

    /// The host's types, functions and words.
    pub fn prelude(&self) -> &'a HostPrelude {
        self.cx.prelude
    }

    /// The declaration's syntax.
    pub fn item(&self) -> ast::KindItem<'t> {
        self.item
    }

    /// The unit's signature as read so far.
    pub fn unit(&self) -> &UnitSig {
        self.unit
    }

    /// The unit's signature, to fill in.
    pub fn unit_mut(&mut self) -> &mut UnitSig {
        self.unit
    }

    /// The traits the declaration says it offers, as written, which the core is
    /// about to look up ([`ItemStep::Head`] only).
    pub fn traits(&self) -> &[&'t SyntaxToken] {
        self.traits
    }

    /// Take the written trait `word` out of what the core looks up: a word the kind
    /// reads as its own (Manifold's `item Lantern: Carried`).
    pub fn take_trait(&mut self, word: &str) -> Option<&'t SyntaxToken> {
        let i = self.traits.iter().position(|t| t.text == word)?;
        Some(self.traits.remove(i))
    }

    /// Take every written trait out of what the core looks up: a kind that offers
    /// none (refused by the hook where it says so).
    pub fn take_traits(&mut self) {
        self.traits.clear();
    }

    /// Report a diagnostic in the declaration's file.
    pub fn report(&mut self, d: Diagnostic) {
        self.diagnostics.push(d);
    }
}

/// Where the core is in reading a declaration of a host kind, at each call of
/// [`super::Dialect::item`]. The hook's answer (`true`: read on) matters at the steps
/// that say so.
pub enum ItemStep<'t, 's> {
    /// The declaration's head is read (its kind, name, modifiers and side), before its
    /// offers and members: join a definition file, keep the kind's data in
    /// [`UnitSig::ext`], claim a written trait, refuse a modifier. `false` drops the
    /// declaration: it declares nothing.
    Head,
    /// A member, before the core reads it. `false` refuses it (the hook says why):
    /// the core reads it no further.
    Member(Member<'t>),
    /// A var was read into [`UnitSig::vars`] at `index`; `broken` when its
    /// declaration is a mistake (reported), kept with no type.
    Var {
        member: ast::VarMember<'t>,
        index: usize,
        broken: bool,
    },
    /// A handler, before the core reads it ([`HandlerHead`]). `false` refuses it.
    Handler(&'s HandlerHead<'t>),
    /// A timer handler (`on every …`) the core has read.
    Timer {
        handler: ast::Handler<'t>,
        sig: &'s mut HandlerSig,
    },
    /// A handler of one of the host's events the core has read.
    Heard {
        handler: ast::Handler<'t>,
        sig: &'s mut HandlerSig,
    },
    /// Every member is read.
    Done,
}

/// What the core knows of a handler before it reads it.
pub struct HandlerHead<'t> {
    /// The handler's syntax.
    pub handler: ast::Handler<'t>,
    /// The event as written, its words joined by `.` (`mover.arrived`).
    pub event: String,
    /// The name of a handler of a call family (`sell` of `on request sell(…)`).
    pub request: Option<&'t SyntaxToken>,
    /// Which of the core's or the host's handler forms it is, if it is one,
    /// whether or not the unit's kind takes it.
    pub form: Option<HandlerForm>,
}

/// A handler form: `on every` and `on start` are the core's, and a host's are its
/// profile's ([`crate::surface::SurfaceProfile::handler_forms`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HandlerForm {
    /// `on every <interval>`: a timer.
    Every,
    /// `on start`: once, when the unit first exists on what carries it.
    Start,
    /// A host's form, by its word and class.
    Host(String, crate::surface::HandlerFormClass),
}

/// What [`super::Dialect::mod_signatures`] sees: every unit of the mod (and the
/// dependencies' public ones after it), which it may change, the host, the assets,
/// and what the dependencies' surfaces list.
pub struct ModSigs<'a> {
    prelude: &'a HostPrelude,
    assets: &'a Assets,
    units: &'a mut [UnitSig],
    deps: &'a [DepFn],
    memory: &'a mut DialectMemory,
}

impl<'a> ModSigs<'a> {
    /// The view a front end gives: `memory` is what the dialect kept of the last
    /// build ([`super::Dialect::new_memory`] for the first).
    pub fn new(
        prelude: &'a HostPrelude,
        assets: &'a Assets,
        units: &'a mut [UnitSig],
        deps: &'a [DepFn],
        memory: &'a mut DialectMemory,
    ) -> Self {
        ModSigs {
            prelude,
            assets,
            units,
            deps,
            memory,
        }
    }

    /// The host's types, functions and words.
    pub fn prelude(&self) -> &'a HostPrelude {
        self.prelude
    }

    /// The assets the mod can name: its own and its dependencies'.
    pub fn assets(&self) -> &'a Assets {
        self.assets
    }

    /// The mod's units, in the order the checker numbers them.
    pub fn units(&self) -> &[UnitSig] {
        self.units
    }

    /// The mod's units, to fill in what the host's rules learn of them.
    pub fn units_mut(&mut self) -> &mut [UnitSig] {
        self.units
    }

    /// The functions the dependencies' surfaces list.
    pub fn deps(&self) -> &'a [DepFn] {
        self.deps
    }

    /// What the dialect keeps between builds, as the type it keeps there: a fresh
    /// default when the memory holds something else.
    pub fn memory<T: Default + Send + Sync + 'static>(&mut self) -> &mut T {
        if !self.memory.is::<T>() {
            *self.memory = Box::new(T::default());
        }
        self.memory
            .downcast_mut::<T>()
            .expect("the memory was just made a T")
    }
}

// ---- Bodies ---------------------------------------------------------------------

/// What [`super::Dialect::enter_body`] sees of a body about to be checked.
#[derive(Clone, Copy)]
pub struct BodyHead<'a> {
    /// The unit the body is of.
    pub unit: &'a UnitSig,
    /// The unit's place among the mod's units.
    pub unit_index: usize,
    /// What kind of body it is.
    pub kind: BodyKind,
    /// The event a handler hears (`tick`); empty for a function.
    pub event: &'a str,
}

/// What [`super::Dialect::enter_body`] hands back: the host's own state for the
/// body, which its other body hooks read through [`BodyApi::state`].
pub struct BodyStart {
    /// The host's per-body state.
    pub state: Box<dyn std::any::Any + Send>,
}

impl Default for BodyStart {
    fn default() -> Self {
        BodyStart {
            state: Box::new(()),
        }
    }
}

/// What a body hook sees of the body being checked: its unit, the host, its typed
/// code so far, and a place to report.
pub struct BodyApi<'a> {
    unit: &'a UnitSig,
    prelude: &'a HostPrelude,
    event: &'a str,
    params: &'a [LocalId],
    stmts: &'a [Stmt],
    code: Option<&'a SyntaxNode>,
    typed: bool,
    state: Option<&'a mut (dyn std::any::Any + Send)>,
    diagnostics: &'a mut Vec<Diagnostic>,
}

impl<'a> BodyApi<'a> {
    /// The view of a body of `unit` the checker gives: its event (empty for a
    /// function), parameters, typed statements and code, and whether it has no error
    /// so far (`typed`).
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        unit: &'a UnitSig,
        prelude: &'a HostPrelude,
        event: &'a str,
        params: &'a [LocalId],
        stmts: &'a [Stmt],
        code: Option<&'a SyntaxNode>,
        typed: bool,
        diagnostics: &'a mut Vec<Diagnostic>,
    ) -> Self {
        BodyApi {
            unit,
            prelude,
            event,
            params,
            stmts,
            code,
            typed,
            state: None,
            diagnostics,
        }
    }

    /// The unit the body is of.
    pub fn unit(&self) -> &'a UnitSig {
        self.unit
    }

    /// The host's types, functions and words.
    pub fn prelude(&self) -> &'a HostPrelude {
        self.prelude
    }

    /// The event a handler hears (`catch_up`); empty for a function.
    pub fn event(&self) -> &'a str {
        self.event
    }

    /// The body's parameters, as locals.
    pub fn params(&self) -> &'a [LocalId] {
        self.params
    }

    /// The body's typed statements.
    pub fn stmts(&self) -> &'a [Stmt] {
        self.stmts
    }

    /// The body's code, for the text of a line it names.
    pub fn code(&self) -> Option<&'a SyntaxNode> {
        self.code
    }

    /// Whether the body has no error so far: a flow rule over its code runs only
    /// on one that typed.
    pub fn typed(&self) -> bool {
        self.typed
    }

    /// The host's state for the body ([`BodyStart::state`]), as the type it is.
    pub fn state<T: 'static>(&mut self) -> Option<&mut T> {
        self.state.as_deref_mut()?.downcast_mut::<T>()
    }

    /// Report a diagnostic about the body.
    pub fn report(&mut self, d: Diagnostic) {
        self.diagnostics.push(d);
    }
}

/// What [`super::Dialect::resolve`] is asked.
#[derive(Clone, Copy)]
pub enum Query<'a> {
    /// A bare name no local, member or global has (`block`).
    Name(&'a patina_syntax::SyntaxToken),
    /// A member of a typed value the core has no member of that name for.
    Member {
        receiver: &'a crate::thir::Expr,
        name: &'a patina_syntax::SyntaxToken,
        called: bool,
    },
    /// A call of a host member whose target the host checks itself (a host form).
    HostForm {
        member: &'a crate::prelude::HostMember,
        call: &'a SyntaxNode,
    },
}

/// An effect the checker meets in a body, as [`super::Dialect::effect`] is told it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectAtom {
    /// A var of the body's unit is read.
    VarRead(usize),
    /// A var of the body's unit is written.
    VarWrite(usize),
    /// A setting of the body's unit is read.
    SettingRead(usize),
    /// An event is emitted.
    Emit,
    /// A task is started.
    Start,
    /// The body waits.
    Wait,
    /// A function is called on another entity.
    RemoteCall,
    /// A unit is added to an entity.
    AddUnit,
    /// A function is called through a trait.
    TraitCall,
    /// `random` is asked.
    Random,
    /// A host member is called, by its binding.
    HostCall(patina_host::BindingId),
    /// A unique value is moved.
    LinearMove,
}

/// What [`super::Dialect::made_bodies`] sees: the mod's units and every body
/// checked so far.
pub struct MadeIn<'a> {
    /// The host's types, functions and words.
    pub prelude: &'a HostPrelude,
    /// The mod's units, then the dependencies' public ones.
    pub units: &'a [UnitSig],
    /// Every checked body: its unit, which body it is, and its typed code.
    pub bodies: &'a [(usize, BodyRef, &'a TypedBody)],
}

// ---- The whole mod --------------------------------------------------------------

/// One checked body of the mod, as [`ModBodies`] lists it.
#[derive(Clone, Copy)]
pub struct BodyIn<'a> {
    /// Its unit's place among the mod's units.
    pub unit: usize,
    /// Which body of the unit it is.
    pub which: BodyRef,
    /// Its typed code.
    pub body: &'a TypedBody,
    /// The file its code is in.
    pub file: &'a str,
}

/// What [`super::Dialect::mod_bodies`] sees: the whole mod, every checked body, and
/// what the mod's manifest asks for.
pub struct ModBodies<'a> {
    /// The mod's id.
    pub mod_id: &'a str,
    /// The host's types, functions and words.
    pub prelude: &'a HostPrelude,
    /// The mod's units, then the dependencies' public ones.
    pub units: &'a [UnitSig],
    /// Every checked body, made ones included.
    pub bodies: &'a [BodyIn<'a>],
    /// The mod's script files and the dependencies' surfaces, by path.
    pub texts: &'a BTreeMap<String, String>,
    /// The functions the dependencies' surfaces list.
    pub deps: &'a [DepFn],
    /// Every `Script("…")` the mod's data files write [Q1].
    pub scripts: &'a [ScriptUse],
    /// The mod's manifest as written, when the build read one.
    pub manifest: Option<&'a str>,
    /// What the manifest asks the platform for (`[permissions] uses`).
    pub uses: &'a [String],
    /// The mod's conserved types (its own, then its dependencies'), by index.
    pub amounts: &'a [String],
    /// The dependencies' conserved types among them: each one's index, and its mod.
    pub amount_owners: &'a [(usize, String)],
}

impl ModBodies<'_> {
    /// Every checked body.
    pub fn bodies(&self) -> &[BodyIn<'_>] {
        self.bodies
    }
}

/// What the core worked out of every body, which a host's whole-mod rules read.
#[derive(Clone, Copy)]
pub struct Summaries<'a> {
    /// What each body reads and writes, by unit and body ([`crate::access`]).
    pub access: &'a BTreeMap<(usize, BodyRef), Access>,
    /// What each function does, closed over its calls, and which compute only
    /// ([`crate::purity`]).
    pub purity: &'a Purity<'a>,
}

/// One place a handler's code makes an effect the host compares between machines
/// (Manifold's predicted handlers), for the debug section.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct EffectSite {
    /// The host's kind of effect (Manifold's: 0 a synced write, 1 a cooldown start,
    /// 2 a tag, 3 a motion start, 4 a motion stop, 5 a sound cue, 6 an effect cue).
    pub kind: u8,
    /// What it is about: a part's full key, a cooldown's key, a cue's key.
    pub key: String,
    /// A field of what `key` names, by its index there.
    pub field: u32,
    /// The file the code is in.
    pub file: String,
    /// Where in it.
    pub range: TextRange,
}

/// A handler's effect sites ([`EffectSite`]), for the debug section.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HandlerEffects {
    /// The handler's unit.
    pub component: usize,
    /// The handler, by its place in the unit's handlers.
    pub handler: usize,
    /// The name the host's records carry (`FrostStaff.on press(@game:cast)`).
    pub name: String,
    /// Where its code makes each effect.
    pub sites: Vec<EffectSite>,
}

/// What [`super::Dialect::mod_bodies`] hands back.
#[derive(Clone, Debug, Default)]
pub struct ModOutputs {
    /// The rules' diagnostics, each in its file: said with the core's, in each file
    /// in source order.
    pub diagnostics: Vec<Diagnostic>,
    /// Diagnostics said after the host backend's own check of the mod's other files
    /// (`patina_backend::HostBackend::check_screens`), in the order given: what the
    /// mod's code needs that its manifest doesn't ask for.
    pub after_files: Vec<Diagnostic>,
    /// Each handler's effect sites, for the debug section.
    pub effects: Vec<HandlerEffects>,
    /// The mod's functions predicted code in another mod may call, by unit and
    /// function ([`Predictable`]).
    // bridge(stage 4): the interface reads these marks through `surface_marks`.
    pub predictable: BTreeMap<(usize, usize), Predictable>,
}

/// One item of the mod's published surface, as [`super::Dialect::surface_marks`]
/// is asked about it.
#[derive(Clone, Copy)]
pub enum SurfaceItem<'a> {
    /// A unit.
    Unit(&'a UnitSig),
    /// A function of a unit.
    Fn(&'a UnitSig, &'a FnSig),
}

/// A comment mark on the published surface (`// predicted`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    /// The mark's text, without its `// `.
    pub text: String,
    /// Whether a release that loses it breaks a dependent.
    pub breaking: bool,
}
