//! What a [`super::Dialect`]'s hooks see: narrow views of the mod and of the body
//! being checked, and what they hand back.

use std::collections::BTreeMap;

use patina_syntax::ast::{self, Member};
use patina_syntax::{SyntaxToken, TextRange};

use super::DialectMemory;
use crate::BodyRef;
use crate::access::Access;
use crate::data::ScriptUse;
use crate::diag::Diagnostic;
use crate::interface::DepFn;
use crate::items::{Assets, HandlerSig, ItemCx, UnitSig};
use crate::prelude::{HostMember, HostPrelude};
use crate::purity::Purity;
use crate::thir::{BodyKind, TypedBody};
use crate::ty::Ty;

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
    pub call_name: Option<&'t SyntaxToken>,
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
    /// Which body of the unit it is.
    pub which: BodyRef,
    /// What kind of body it is.
    pub kind: BodyKind,
    /// The body is a handler's code that waits, checked as the function it runs as
    /// (`which` is that function) [M2].
    pub handler_fn: bool,
    /// The event a handler hears (`tick`); empty for a function.
    pub event: &'a str,
}

/// What [`super::Dialect::enter_body`] hands back: what the host says of the body
/// before its code is read, and the host's own state for it, which its other body
/// hooks read through [`BodyApi::state`].
pub struct BodyStart {
    /// The host's per-body state.
    pub state: Box<dyn std::any::Any + Send>,
    /// Whether the body's code may wait at all, as the host's rules say (`false`
    /// for Manifold's predicted handlers, its client code and `on catch_up`). The
    /// host says why at the wait itself ([`EffectAtom::Wait`]); this only keeps the
    /// core from a rule that matters where a wait could stand (a loop none of whose
    /// turns waits, P0890).
    pub waits: bool,
    /// Whether the body's code runs ahead on a local machine outside its context
    /// blocks, and again on the authority (Manifold's predicted handlers): a call
    /// there on a carrier still to come is made as written, since nothing there
    /// makes one.
    pub ahead: bool,
}

impl Default for BodyStart {
    fn default() -> Self {
        BodyStart {
            state: Box::new(()),
            waits: true,
            ahead: false,
        }
    }
}

/// What [`super::Dialect::resolve`] is asked.
pub enum Query<'a> {
    /// A bare name no local, var, setting, need or constant has, before the core
    /// reads it as its kind's receiver or the host's global (Manifold's `team`, and
    /// `entity` where there is none): the name, and the expression's range.
    Name(&'a patina_syntax::SyntaxToken, TextRange),
    /// A member of a typed value (`me.Wand`, `soil.moisture`), asked before the
    /// core's own lookup of the host's members and the language's (a value the
    /// core has already told apart, a dependency's unit by its mod or a unit a
    /// setting carries, is not asked): the expression it is, its receiver cloned
    /// into it. A dialect answers only the members its rules give meaning, and
    /// says nothing of the rest. An answer to a call (`call`, its arguments as
    /// written) checks them itself.
    Member {
        receiver: &'a crate::thir::Expr,
        name: &'a patina_syntax::SyntaxToken,
        call: Option<&'a [ast::Arg<'a>]>,
        /// The whole expression, call included: the answer's range.
        range: TextRange,
    },
    /// A member of a typed value the core and the host give its type none of,
    /// before the core says so: an answer means the host said what is wrong itself
    /// (Manifold's members only players have, on a parameter that could be any
    /// entity [F2]), and its expression is not used.
    Missing {
        receiver: &'a crate::thir::Expr,
        name: &'a patina_syntax::SyntaxToken,
        called: bool,
    },
    /// `word.name(…)`, where `word` is a bare word (Manifold's `realm`), before the
    /// core reads `word` as a value and the call as a method of it: the call, when
    /// the word is the host's. The dialect checks that the code doesn't name
    /// something of its own `word` ([`super::BodyApi::is_local`], the unit's vars,
    /// settings and needs), and checks the arguments itself.
    WordCall {
        word: &'a patina_syntax::SyntaxToken,
        /// Where the word is written.
        at: TextRange,
        name: &'a patina_syntax::SyntaxToken,
        args: &'a [ast::Arg<'a>],
        /// The whole call.
        range: TextRange,
        /// How the call is written, for [`super::BodyApi::remote_call`].
        how: super::CallHow,
    },
    /// A call of a host member whose target the profile lists as a host form
    /// ([`patina_host::surface::SurfaceProfile::host_forms`]): the dialect checks
    /// it, and answers every form its profile lists.
    HostForm(super::HostFormCall<'a>),
}

/// What [`super::Dialect::place`] makes of an assignment to `base.field`.
pub enum PlaceAnswer {
    /// Nothing of the host's: the core reads the place.
    Pass,
    /// The host's, and refused: it said why. Nothing is assigned.
    Refused,
    /// The host's own place, with its name as a message says it (`block.stage`).
    Place {
        place: crate::thir::HostPlace,
        name: String,
    },
}

/// An effect the checker meets in a body, as [`super::Dialect::effect`] is told it
/// (with where it is written). The core asks its profile's side table first
/// ([`patina_host::surface::SideDecl::refuses`], by [`EffectAtom::name`]), then the
/// dialect.
#[derive(Clone, Copy, Debug)]
pub enum EffectAtom<'a> {
    /// The code waits here, at a stage of the core's own check of whether it may
    /// ([`WaitStage`]); `what` says what waits, as a message starts it (`` `wait`
    /// pauses here ``).
    Wait { stage: WaitStage, what: &'a str },
    /// A place is assigned to (not through a map, a host's setter or another
    /// unit's function): its type, and its name as a message says it.
    Assign { ty: Ty, name: &'a str },
    /// An event of the body's unit is emitted, by its place in the unit's events.
    Emit(usize),
    /// A function is started as a task.
    Start,
    /// A host member is called, its arguments checked.
    HostCall(&'a HostMember),
    /// A function of a unit on another carrier is called (or its var read).
    RemoteCall,
    /// A unit is added to a carrier, by its place among the mod's units.
    AddUnit(usize),
    /// A context block opens: its word (`server`).
    Context(&'a str),
    /// `break` or `continue` (its word) inside a context block, with no loop of its
    /// own inside the block but one around it.
    LeaveContext(&'a str),
    /// A function that gives back a value gives none: a bare `return` (`end`
    /// false), or the end of its code (`end` true).
    NoValue { end: bool },
}

impl EffectAtom<'_> {
    /// The atom's name in a side's table of refusals
    /// ([`patina_host::surface::SideDecl::refuses`]).
    pub fn name(&self) -> &'static str {
        match self {
            EffectAtom::Wait { .. } => "wait",
            EffectAtom::Assign { .. } => "assign",
            EffectAtom::Emit(_) => "emit",
            EffectAtom::Start => "start",
            EffectAtom::HostCall(_) => "host_call",
            EffectAtom::RemoteCall => "remote_call",
            EffectAtom::AddUnit(_) => "add_unit",
            EffectAtom::Context(_) => "context",
            EffectAtom::LeaveContext(_) => "leave_context",
            EffectAtom::NoValue { .. } => "no_value",
        }
    }
}

/// Where in the core's own check of a wait a host's rule is asked
/// ([`EffectAtom::Wait`]): a refusal said at a stage is the only one said, so a
/// host's rules keep their place among the core's. In order:
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaitStage {
    /// Before anything: the body's code can't wait wherever the wait is, even in a
    /// closure (Manifold's item handlers).
    Body,
    /// After a closure's refusal and a loop's: the body's own code can't wait,
    /// before what holds the body is asked (Manifold's `on catch_up`).
    Code,
    /// After a struct's or a file's function and a `defer` (Manifold's predicted
    /// code, and editor code, which says why itself at the wait).
    Statement,
    /// After a started call's arguments, before a handler's or a timer's run that
    /// can't pause (Manifold's block timers).
    Run,
}

/// What a host's rule made of an effect ([`super::Dialect::effect`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Verdict {
    /// Nothing to say: the core goes on with its own rules.
    #[default]
    Pass,
    /// Refused, and said why: the core says nothing more of it.
    Refused,
}

/// What an editor may offer in some code ([`super::Dialect::offers`]): a name the
/// code could write there, which the host may say the code can't use.
#[derive(Clone, Copy, Debug)]
pub enum Offer<'a> {
    /// A host member or global (`entity.position`, `world.time`).
    Member(&'a HostMember),
    /// A var of the unit whose members are listed.
    Var(&'a crate::items::VarSig),
    /// A setting of the unit whose members are listed.
    Setting(&'a crate::items::SettingSig),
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
    pub conserved: &'a [String],
    /// The dependencies' conserved types among them: each one's index, and its mod.
    pub conserved_owners: &'a [(usize, String)],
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

/// One place a host's data file names a member of one of the mod's units
/// ([`super::Dialect::data_refs`]): Manifold's brain file's `Script("Magpie.shininess")`.
/// An editor's rename of the member, or of its unit, follows into it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DataRef {
    /// The file, as the mod names it (`data/brains/magpie.ron`).
    pub file: String,
    /// The name as written: a bare `member`, `Unit.member`, or a unit of the host's
    /// world's under its global (`world.Seasons.grazing_factor`, the profile's
    /// [`GlobalRole::World`](patina_host::roles::GlobalRole)). A name with a `:` is
    /// another mod's, and is left alone.
    pub name: String,
    /// Where the name is in the file: a name written with escapes, whose range is
    /// longer than its text, is left alone.
    pub range: TextRange,
}

/// What an editor marks a value with, where the checker knows something of it that
/// its text doesn't show: each a semantic-token modifier of the language server's
/// legend (`spent`, `unchecked`), which an editor greys or tints by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ValueMark {
    /// A unique value written where it is handed over, or after: it is no longer
    /// there (the core's own, from its unique-value pass [A6]).
    Spent,
    /// A value from outside the server's trust, not yet compared with anything (a
    /// host's: Manifold's values from a player's screen, P0519 [A7]).
    Unchecked,
}

/// One marked value of the mod's code ([`super::Dialect::value_marks`]).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MarkedValue {
    /// The file it is written in, as the mod names it.
    pub file: String,
    /// Where it is written: the name, or the place (`sold.item`).
    pub range: TextRange,
    /// What it is marked with.
    pub mark: ValueMark,
}

/// What [`super::Dialect::value_marks`] reads: the checked mod.
#[derive(Clone, Copy)]
pub struct MarksIn<'a> {
    /// The host's types, functions and words.
    pub prelude: &'a HostPrelude,
    /// The mod's units, then its dependencies' (each with `foreign` set).
    pub units: &'a [UnitSig],
    /// Every checked body of the mod.
    pub bodies: &'a [BodyIn<'a>],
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
    pub unit: usize,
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
    /// The surface marks of the mod's functions (`predicted`), by unit and function:
    /// each a word the host's profile declares ([`patina_host::surface::MarkDecl`]),
    /// which the core writes after the function's line on the mod's published
    /// surface.
    pub marks: BTreeMap<(usize, usize), Vec<String>>,
}
