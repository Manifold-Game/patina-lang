//! Creatures [H1, H2]: what the checker knows of a mod's brain files.
//!
//! A creature's brain stays data: its senses, memories, activities and state
//! trees. A brain file names script code with `Script("name")`, and each place it
//! can stand expects a shape: a consideration's input a score, a target a setting,
//! `var` or function giving an entity or a place, a condition a function giving
//! `bool`, a task a function giving `Outcome`, an impulse an event [H2]. The
//! compiler reads the brain files and checks both ways.
//!
//! The host's backend reads the files (`patina_manifold::brain_defs`): this holds
//! only what it found, so the checker needs no file format. Of a brain file the
//! checker reads its brains' keys, memories, senses' writes and activities, its
//! state trees' keys, every `Script(…)` with its shape, and the memory kinds the
//! mod declares; the engine is the authority on everything else in the file.

use patina_syntax::TextRange;

/// What a `Script("…")` stands for, by where it stands [H2].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SlotShape {
    /// A consideration's input: computes only, gives a plain number.
    Score,
    /// A condition: computes only, gives `bool`.
    Condition,
    /// A target: a setting, `var` or function giving an entity or a place.
    Target,
    /// A step of a state: a function giving `Outcome`, which may wait.
    Task,
    /// An impulse's or a transition's event: an `event` the component declares.
    Event,
}

impl SlotShape {
    /// How a message names it: "a consideration", "a task".
    pub fn a(self) -> &'static str {
        match self {
            SlotShape::Score => "a consideration",
            SlotShape::Condition => "a condition",
            SlotShape::Target => "a target",
            SlotShape::Task => "a task",
            SlotShape::Event => "an event",
        }
    }
}

/// One `Script("…")` of a brain file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Slot {
    /// As written: `shininess`, `Magpie.shininess`, `base-logic:flee_score`,
    /// `world.Seasons.grazing_factor`.
    pub name: String,
    pub shape: SlotShape,
    /// The name's text, inside its quotes.
    pub range: TextRange,
    /// Its line in the file, from 1: how a script's message names the place.
    pub line: u32,
    /// The activity it belongs to, by key: a consideration's, or an activity's
    /// `targets`. None in a state tree.
    pub activity: Option<String>,
    /// Where it stands in its brain, as a child brain's merge reads it: the
    /// brain's field (`kind`, `impulses`), the field of the brain's kind
    /// (`activities`) when that is `kind`, and its activity's field
    /// (`considerations`, `targets`) when it is in one. Empty in a state tree.
    pub field: String,
    pub kind_field: Option<String>,
    pub activity_field: Option<String>,
}

/// Where an activity's candidate targets come from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TargetSource {
    /// No target.
    None,
    /// The agent's owner.
    Owner,
    /// A memory's entity, by kind.
    Memory(String),
    /// What script code gives, by name.
    Script(String),
    /// Anything else (`Knowledge`, `SmartObjects`, …), by its name: entities.
    Other(String),
}

/// One activity of a full brain: its key, the state tree it runs, and where its
/// candidates come from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ActivityDef {
    pub id: String,
    pub tree: String,
    pub targets: TargetSource,
    /// The fields it writes: a child brain's activity patches its parent's field
    /// by field.
    pub fields: Vec<String>,
}

/// One `Brain(…)`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BrainDef {
    pub key: String,
    /// The file, as the mod names it (`data/brains/magpie.ron`, or a corpus
    /// folder's `magpie.brain.ron`).
    pub file: String,
    pub key_range: TextRange,
    /// The memory kinds it lists, each with where.
    pub memories: Vec<(String, TextRange)>,
    /// The memory kinds an `Items` sense writes: each holds a drop.
    pub drop_memories: Vec<String>,
    pub activities: Vec<ActivityDef>,
    pub slots: Vec<Slot>,
    /// The brain it extends (`parent: "game:bird"`), and where the key is written.
    pub parent: Option<(String, TextRange)>,
    /// `abstract: true`: no creature runs it but through a brain that extends it.
    pub is_abstract: bool,
    /// The fields it writes, as a merge over its parent reads them.
    pub fields: Vec<String>,
    /// Its kind's variant (`Full`), and the fields that kind writes.
    pub kind: Option<String>,
    pub kind_fields: Vec<String>,
    /// The activities it removes from its parent's (`"-game:roost"`).
    pub removed_activities: Vec<String>,
}

/// One `StateTree(…)`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TreeDef {
    pub key: String,
    pub file: String,
    pub key_range: TextRange,
    pub slots: Vec<Slot>,
}

/// A memory kind's value type, as data declares it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MemoryType {
    Flag,
    Int,
    Tick,
    Number,
    Tag,
    Position,
    Entity,
    /// Up to this many entities.
    EntityList(u8),
    /// A name this compiler does not know: the engine's to refuse.
    Unknown(String),
}

/// One `MemoryKind(…)`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MemoryKindDef {
    pub key: String,
    /// The file, as the mod names it; empty for the engine's own kinds.
    pub file: String,
    pub key_range: TextRange,
    pub value: MemoryType,
    pub persist: bool,
}

/// What one brain file holds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct BrainData {
    pub brains: Vec<BrainDef>,
    pub trees: Vec<TreeDef>,
    pub memory_kinds: Vec<MemoryKindDef>,
}

/// A file's name without its folders, as a message names it.
pub fn file_name(file: &str) -> &str {
    file.rsplit(['/', '\\']).next().unwrap_or(file)
}

impl BrainDef {
    pub fn file_name(&self) -> &str {
        file_name(&self.file)
    }

    pub fn activity(&self, id: &str) -> Option<&ActivityDef> {
        self.activities.iter().find(|a| a.id == id)
    }
}

impl TreeDef {
    pub fn file_name(&self) -> &str {
        file_name(&self.file)
    }
}

// ---- Parent brains, merged as the engine merges them [H2] ----------------------------

/// A brain as the creatures that run it have it: its own and its parents' fields,
/// merged root first as the engine's inheritance step merges them (`manifold-ai`'s
/// `inherit_brains`): a child's activity patches its parent's field by field, an
/// activity written `"-key"` is removed, memories merge by key, a kind of another
/// variant replaces the parent's, and any other field the child writes replaces the
/// parent's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergedBrain<'a> {
    pub key: String,
    pub is_abstract: bool,
    pub memories: Vec<String>,
    pub drop_memories: Vec<String>,
    pub activities: Vec<ActivityDef>,
    /// Every `Script` it has, each with the file it is written in.
    pub slots: Vec<(&'a str, &'a Slot)>,
    /// Its kind's variant, after the merge.
    kind: Option<String>,
}

impl MergedBrain<'_> {
    pub fn activity(&self, id: &str) -> Option<&ActivityDef> {
        self.activities.iter().find(|a| a.id == id)
    }
}

/// The brains `key` extends, root first, ending with `key`'s own: as far as the
/// chain is the mod's own brains and has no circle (the engine reports either).
fn chain<'a>(assets: &'a Assets, key: &str) -> Vec<&'a BrainDef> {
    let mut out: Vec<&BrainDef> = Vec::new();
    let mut at = assets.brain(key);
    while let Some(b) = at {
        if out.iter().any(|o| o.key == b.key) {
            break;
        }
        out.push(b);
        at = b.parent.as_ref().and_then(|(p, _)| assets.brain(p));
    }
    out.reverse();
    out
}

/// Whether a slot of the merge so far stays once `child` is merged over it.
fn slot_stays(slot: &Slot, kind_now: Option<&str>, child: &BrainDef) -> bool {
    if slot.field == "kind" {
        if !child.fields.iter().any(|f| f == "kind") {
            return true;
        }
        // A kind of another variant replaces the parent's whole.
        if child.kind.is_none() || child.kind.as_deref() != kind_now {
            return false;
        }
        return match slot.kind_field.as_deref() {
            Some("activities") => {
                let Some(id) = slot.activity.as_deref() else {
                    return true;
                };
                if child.removed_activities.iter().any(|r| r == id) {
                    return false;
                }
                match child.activity(id) {
                    // The child's activity patches its parent's field by field.
                    Some(a) => !slot
                        .activity_field
                        .as_ref()
                        .is_some_and(|f| a.fields.contains(f)),
                    None => true,
                }
            }
            // Merged by key: the parent's stay beside the child's.
            Some("behaviours") => true,
            Some(f) => !child.kind_fields.iter().any(|k| k == f),
            None => true,
        };
    }
    // Merged by key.
    if matches!(slot.field.as_str(), "params" | "senses" | "memories") {
        return true;
    }
    !child.fields.contains(&slot.field)
}

/// Brain `key` merged over the brains it extends ([`MergedBrain`]); none when the
/// mod has no brain `key`.
pub fn merged<'a>(assets: &'a Assets, key: &str) -> Option<MergedBrain<'a>> {
    let chain = chain(assets, key);
    let (root, rest) = chain.split_first()?;
    let mut m = MergedBrain {
        key: root.key.clone(),
        is_abstract: root.is_abstract,
        memories: root
            .memories
            .iter()
            .map(|(k, _)| k.clone())
            .filter(|k| !k.starts_with('-'))
            .collect(),
        drop_memories: root.drop_memories.clone(),
        activities: root.activities.clone(),
        slots: root.slots.iter().map(|s| (root.file.as_str(), s)).collect(),
        kind: root.kind.clone(),
    };
    for c in rest {
        let writes = |f: &str| c.fields.iter().any(|w| w == f);
        m.slots.retain(|(_, s)| slot_stays(s, m.kind.as_deref(), c));
        m.slots.extend(c.slots.iter().map(|s| (c.file.as_str(), s)));
        if writes("memories") {
            for (k, _) in &c.memories {
                match k.strip_prefix('-') {
                    Some(gone) => m.memories.retain(|have| have != gone),
                    None if !m.memories.contains(k) => m.memories.push(k.clone()),
                    None => {}
                }
            }
        }
        if writes("senses") && !c.drop_memories.is_empty() {
            m.drop_memories = c.drop_memories.clone();
        }
        if writes("kind") {
            if c.kind.is_none() || c.kind != m.kind {
                m.activities = c.activities.clone();
            } else {
                m.activities
                    .retain(|a| !c.removed_activities.contains(&a.id));
                for a in &c.activities {
                    match m.activities.iter_mut().find(|have| have.id == a.id) {
                        Some(have) => {
                            if a.fields.iter().any(|f| f == "tree") {
                                have.tree = a.tree.clone();
                            }
                            if a.fields.iter().any(|f| f == "targets") {
                                have.targets = a.targets.clone();
                            }
                            for f in &a.fields {
                                if !have.fields.contains(f) {
                                    have.fields.push(f.clone());
                                }
                            }
                        }
                        None => m.activities.push(a.clone()),
                    }
                }
            }
            m.kind = c.kind.clone();
        }
        m.key = c.key.clone();
        m.is_abstract = c.is_abstract;
    }
    Some(m)
}

/// The memory kinds brain `key` lists, its parents' merged in [H6].
pub fn memories_of(assets: &Assets, key: &str) -> Vec<String> {
    merged(assets, key).map(|m| m.memories).unwrap_or_default()
}

/// The archetypes that run brain `key` (their `manifold-ai:brain` names it, a patch's
/// over the archetype's own), by key, in key order.
pub fn archetypes_running(assets: &Assets, key: &str) -> Vec<String> {
    let mut out = Vec::new();
    let patched: Vec<(&str, &str)> = assets
        .iter()
        .filter(|(_, k)| *k == ARCHETYPE_BRAIN_PATCH)
        .filter_map(|(v, _)| v.split_once('#'))
        .collect();
    for (v, kind) in assets.iter() {
        let Some((owner, brain)) = v.split_once('#') else {
            continue;
        };
        let runs = match kind {
            ARCHETYPE_BRAIN => brain == key && !patched.iter().any(|(o, _)| *o == owner),
            ARCHETYPE_BRAIN_PATCH => brain == key,
            _ => false,
        };
        if runs && !out.iter().any(|o: &String| o == owner) {
            out.push(owner.to_string());
        }
    }
    out.sort();
    out
}

/// The bookkeeping kind of an archetype's brain, `"<archetype>#<brain>"`, as its
/// own data names it; and as a patch of it (`.update.ron`) does, which wins.
pub const ARCHETYPE_BRAIN: &str = "archetype_brain";
pub const ARCHETYPE_BRAIN_PATCH: &str = "archetype_brain_patch";

/// Whether archetype `archetype` carries the component keyed `key` (`game:crow`),
/// or, with no key known, one named `snake` in any namespace.
fn carries(assets: &Assets, archetype: &str, key: Option<&str>, snake: &str) -> bool {
    assets
        .iter()
        .filter(|(_, k)| *k == "archetype_component")
        .filter_map(|(v, _)| v.split_once('#'))
        .filter(|(owner, _)| *owner == archetype)
        .any(|(_, c)| match key {
            Some(key) => c == key,
            None => c.split_once(':').is_some_and(|(_, n)| n == snake),
        })
}

// ---- Checked both ways [H2] -------------------------------------------------------

use crate::diag::Diagnostic;
use crate::items::{Assets, ComponentSig, a_type, closest, type_name};
use crate::prelude::HostPrelude;
use crate::ty::{Repr, Ty};

/// The member of a component a brain file names [H2].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HookMember {
    Fn(usize),
    Setting(usize),
    Var(usize),
}

/// What a hook at a place is given, from the brain: its activity's target, or the
/// context's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Candidate {
    /// Nothing: the activity has no targets, or the place gives the candidates.
    None,
    /// An entity.
    Entity,
    /// A drop an `Items` sense noticed: an `ItemDrop`, or any `Entity`.
    Drop,
}

/// One place a brain file names a member of a component [H2].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct HookUse {
    /// The name as the brain file writes it: `shininess`, `Magpie.shininess`.
    pub written: String,
    pub member: HookMember,
    pub shape: SlotShape,
    /// The brain file, as the mod names it.
    pub file: String,
    /// The brain it serves, by key; none for a state tree no brain of the mod runs.
    pub brain: Option<String>,
    pub candidate: Candidate,
    /// Its line in the brain file.
    pub line: u32,
    /// A world component's function, named `world.Seasons.grazing_factor`: the
    /// brain's hook runs on the creature and calls it on the world's carrier, as
    /// `world.Seasons.grazing_factor()` would [H2].
    pub world: bool,
}

impl HookUse {
    /// The brain file's name without its folders, as messages name it.
    pub fn file_name(&self) -> &str {
        file_name(&self.file)
    }
}

/// One `Script("…")`, with what its file says around it.
struct Place<'a> {
    slot: &'a Slot,
    file: &'a str,
    /// The brains it serves: its own, or those whose activities run its tree.
    brains: Vec<String>,
    candidate: Candidate,
    /// It is an activity's `targets`: it gives the candidates, entities only.
    gives_candidates: bool,
    /// The archetypes that run it, each with the brain it runs it through: the
    /// brain it is written in, or one that extends it. Each must carry what it
    /// names [H2].
    runs: Vec<(String, String)>,
}

/// What an activity's hooks are given: the activity's target, from where its
/// candidates come, in the brain as merged with its parents.
fn candidate_of_merged(b: &MergedBrain<'_>, a: &ActivityDef) -> Candidate {
    match &a.targets {
        TargetSource::None => Candidate::None,
        TargetSource::Memory(k) if b.drop_memories.contains(k) => Candidate::Drop,
        _ => Candidate::Entity,
    }
}

/// A name a brain file writes stands on component `component` of whichever creature
/// runs it: each archetype that runs the brain, directly or through a brain that
/// extends it, must carry that component. An error at the name for each one that
/// doesn't, naming it (P0628) [H2; shared and parent brains checked per creature].
fn on_each_creature(
    place: &Place<'_>,
    prelude: &HostPrelude,
    assets: &Assets,
    component: &str,
    out: &mut Vec<(String, Diagnostic)>,
) {
    let key = prelude.component_keys.get(component).map(String::as_str);
    let snake = crate::predict::snake(component.rsplit('.').next().unwrap_or(component));
    let written = place.slot.name.as_str();
    let own = place.brains.first().map(String::as_str);
    for (archetype, brain) in &place.runs {
        if carries(assets, archetype, key, &snake) {
            continue;
        }
        let through = if place.slot.field.is_empty() {
            format!("`{brain}`, whose activity runs this state tree,")
        } else if Some(brain.as_str()) == own {
            "this brain".to_string()
        } else {
            format!("`{brain}`, which extends this brain,")
        };
        let what = key.map_or_else(
            || format!("`{component}`"),
            |k| format!("`{component}` (`{k}`)"),
        );
        out.push((
            place.file.to_string(),
            Diagnostic::error(
                "P0628",
                place.slot.range,
                format!(
                    "`{archetype}` runs {through} and doesn't carry `{component}`, which `{written}` is on"
                ),
            )
            .help(format!(
                "add {what} to `{archetype}`'s components, or name something a component it carries has"
            ))
            .in_file(place.file),
        ));
    }
}

/// Two activities run one tree: what both give.
fn merge(a: Candidate, b: Candidate) -> Candidate {
    match (a, b) {
        (x, y) if x == y => x,
        (Candidate::None, _) | (_, Candidate::None) => Candidate::None,
        _ => Candidate::Entity,
    }
}

/// How a place is named in a message, and what it needs.
fn place_words(shape: SlotShape, gives_candidates: bool) -> (&'static str, &'static str) {
    match shape {
        SlotShape::Score => ("a consideration's input", "a consideration needs a number"),
        SlotShape::Condition => ("a condition", "a condition needs a `bool`"),
        SlotShape::Target if gives_candidates => (
            "an activity's targets",
            "an activity's targets are entities",
        ),
        SlotShape::Target => ("a target", "a target needs an entity or a place"),
        SlotShape::Task => ("a task", "a task needs a function that returns `Outcome`"),
        SlotShape::Event => ("an event", "an event is one the component declares"),
    }
}

/// Whether `ty` is something a target hook can give: an entity (or something that
/// is one: a player's body, a placed thing, an entity of the host's) or a place,
/// or a `?` of one. An activity's candidates are entities only.
fn targetable(ty: Ty, entities_only: bool) -> bool {
    let ty = ty.inner().unwrap_or(ty);
    match ty {
        Ty::Entity | Ty::Player => true,
        Ty::Host(h) => match h.repr {
            Repr::Entity | Repr::Placed => true,
            Repr::Point => !entities_only,
            _ => false,
        },
        _ => false,
    }
}

/// The shape a function giving `ret` would fit, if any.
fn shape_of_result(ret: Ty, outcome: Option<Ty>) -> Option<SlotShape> {
    match ret {
        Ty::Int | Ty::Float => Some(SlotShape::Score),
        Ty::Bool => Some(SlotShape::Condition),
        t if Some(t) == outcome => Some(SlotShape::Task),
        t if targetable(t, false) => Some(SlotShape::Target),
        _ => None,
    }
}

/// What a name a brain file writes stands for.
enum Found {
    /// A member of the mod's component `ci`.
    Member(usize, HookMember),
    /// A function of the mod's component `ci`, named with `world.`: called on the
    /// world's carrier [H2].
    World(usize, usize),
    /// A dependency's function, by its index among the surfaces' ([`DepFn`]).
    Dep(usize),
    /// An error, said already.
    Reported,
}

// ---- Another mod's functions [X4] -------------------------------------------------

/// A function a dependency's surface lists: a `pub fn` of one of its `pub`
/// components, its signature as the mod being built names its types, and whether
/// it computes only [H2, H3, X4]. Its body stays with its mod.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DepFn {
    /// The dependency, by its id (`base-logic`).
    pub module: String,
    pub component: String,
    pub name: String,
    pub params: Vec<Ty>,
    pub ret: Ty,
    pub computes_only: bool,
}

/// The functions dependency `module`'s surface lists ([`crate::Interface`]): its
/// text and that text's tree. A function whose types the mod being built can't
/// name is left out: no place a brain file has could take it.
pub fn surface_fns(
    prelude: &HostPrelude,
    module: &str,
    text: &str,
    tree: &patina_syntax::SyntaxNode,
) -> Vec<DepFn> {
    use crate::surface::KindClass;
    use patina_syntax::ast;
    let Some(sf) = ast::SourceFile::cast(tree) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let words = prelude.words();
    for c in words.items(sf, KindClass::Attached) {
        let Some(component) = c.name() else { continue };
        for m in c.members() {
            let ast::Member::Fn(f) = m else { continue };
            let Some(name) = f.name() else { continue };
            let mut diags = Vec::new();
            let mut ty = |t: Option<ast::TypeRef<'_>>| {
                t.and_then(|t| crate::items::written_type(prelude, &[], t, &mut diags))
                    .filter(|t| !t.is_error())
            };
            let params: Option<Vec<Ty>> = f.params().map(|p| ty(p.ty())).collect();
            let ret = match f.ret() {
                Some(r) => ty(Some(r)),
                None => Some(Ty::Unit),
            };
            let (Some(params), Some(ret)) = (params, ret) else {
                continue;
            };
            // The surface marks one that computes only on its line.
            let start = f.range().start as usize;
            let line = text[start..].lines().next().unwrap_or("");
            out.push(DepFn {
                module: module.to_string(),
                component: component.text.clone(),
                name: name.text.clone(),
                params,
                ret,
                computes_only: line.contains(crate::interface::COMPUTES_ONLY),
            });
        }
    }
    out
}

/// Whether dependency function `f` fits `place`'s shape, said at the brain file's
/// name when it doesn't: its mod's script is not this mod's to point at [H2, X4].
/// A score, a condition and a target must be ones its mod says compute only [H3].
fn fits_dep(
    place: &Place<'_>,
    f: &DepFn,
    prelude: &HostPrelude,
    out: &mut Vec<(String, Diagnostic)>,
) {
    let shape = place.slot.shape;
    let written = place.slot.name.as_str();
    let at = place.slot.range;
    let brain_file = file_name(place.file);
    let mut say = |d: Diagnostic| out.push((place.file.to_string(), d.in_file(place.file)));
    let outcome = prelude.host_ty("Outcome");
    let (where_, need) = place_words(shape, place.gives_candidates);
    let ok = match shape {
        SlotShape::Score => matches!(f.ret, Ty::Int | Ty::Float) || f.ret.is_quantity(),
        SlotShape::Condition => f.ret == Ty::Bool,
        SlotShape::Target => targetable(f.ret, place.gives_candidates),
        SlotShape::Task => Some(f.ret) == outcome,
        SlotShape::Event => false,
    };
    if !ok {
        let is = if f.ret == Ty::Unit {
            "gives nothing back".to_string()
        } else {
            let mut is = format!("returns `{}`", type_name(prelude, f.ret));
            if let Some(other) = shape_of_result(f.ret, outcome).filter(|s| *s != shape) {
                is.push_str(&format!(", so it is {}", other.a()));
            }
            is
        };
        say(Diagnostic::error(
            "P0482",
            at,
            format!("`{written}` {is}, but here it is {where_}: {need}."),
        ));
        return;
    }
    let what = shape.a();
    if shape == SlotShape::Score && f.ret.is_quantity() {
        say(Diagnostic::error(
            "P0485",
            at,
            format!(
                "`{written}` is {what} ({brain_file}): a score is a plain number, and it returns {}",
                a_type(prelude, f.ret)
            ),
        ));
        return;
    }
    if f.params.len() > 1 {
        say(Diagnostic::error(
            "P0486",
            at,
            format!(
                "`{written}` takes {} values, and the brain gives {what} one at most, its target",
                f.params.len()
            ),
        ));
        return;
    }
    if let Some(&p) = f.params.first() {
        let given = if place.gives_candidates {
            Candidate::None
        } else {
            place.candidate
        };
        let fine = match given {
            Candidate::None => false,
            Candidate::Entity => p == Ty::Entity,
            Candidate::Drop => p == Ty::Entity || Some(p) == prelude.host_ty("ItemDrop"),
        };
        if !fine {
            let why = match given {
                Candidate::None => "the brain gives it nothing here".to_string(),
                Candidate::Entity => format!(
                    "the brain gives it an `Entity` here, and it takes {}",
                    a_type(prelude, p)
                ),
                Candidate::Drop => format!(
                    "the brain gives it the drop it noticed here, an `ItemDrop` or an `Entity`, and it takes {}",
                    a_type(prelude, p)
                ),
            };
            say(Diagnostic::error(
                "P0486",
                at,
                format!("`{written}` is {what} ({brain_file}): {why}"),
            ));
            return;
        }
    }
    // It works things out only, by its mod's word: the brain file can't see its
    // body [H3].
    if matches!(
        shape,
        SlotShape::Score | SlotShape::Condition | SlotShape::Target
    ) && !f.computes_only
    {
        say(
            Diagnostic::error(
                "P0491",
                at,
                format!(
                    "`{written}` is {what} here, so it can only work things out, and `{}` doesn't say it computes only",
                    f.module
                ),
            )
            .help(format!(
                "A mod's surface marks each `pub` function that changes nothing; `{}` isn't marked. Name one that is, or do this in a task.",
                f.name
            )),
        );
    }
}

/// The member `name` of component `c`, if it has one a brain can name.
fn member_of(c: &ComponentSig, name: &str) -> Option<HookMember> {
    c.func(name)
        .filter(|(_, f)| own_fn(f))
        .map(|(i, _)| HookMember::Fn(i))
        .or_else(|| c.setting(name).map(|(i, _)| HookMember::Setting(i)))
        .or_else(|| c.var(name).map(|(i, _)| HookMember::Var(i)))
}

/// A function the component's own source writes (not one the build makes).
fn own_fn(f: &crate::items::FnSig) -> bool {
    f.getter.is_none() && f.held.is_none() && f.default_of.is_none() && f.of_handler.is_none()
}

/// Every name of `c` a brain can name.
fn names_of(c: &ComponentSig) -> impl Iterator<Item = &str> {
    c.fns
        .iter()
        .filter(|f| own_fn(f))
        .map(|f| f.name.as_str())
        .chain(c.settings.iter().map(|s| s.name.as_str()))
        .chain(c.vars.iter().map(|v| v.name.as_str()))
}

const BOTH_WAYS: &str = "Brain files are checked against the scripts they name, both ways.";

/// What `place`'s name stands for, among the mod's components (`comps`, by index
/// in the mod's list); an error at the name when it is nothing a script of the mod
/// has.
fn resolve(
    place: &Place<'_>,
    prelude: &HostPrelude,
    components: &[ComponentSig],
    comps: &[usize],
    deps: &[DepFn],
    out: &mut Vec<(String, Diagnostic)>,
) -> Found {
    let written = place.slot.name.as_str();
    let at = place.slot.range;
    let mut say = |d: Diagnostic| out.push((place.file.to_string(), d.in_file(place.file)));
    // A world component's function: `world.Seasons.grazing_factor` [H2].
    if let Some(rest) = written.strip_prefix("world.") {
        return resolve_world(place, rest, components, comps, out);
    }
    // Another mod's function, against its surface [X4].
    if let Some((module, name)) = written.split_once(':') {
        if !prelude.deps.iter().any(|d| d == module) {
            say(
                Diagnostic::error("P0483", at, format!("this mod doesn't depend on `{module}`"))
                    .help(format!(
                        "add `{module}` under `[deps]` in mod.toml, or name a function of this mod's own: `Script(\"{name}\")`"
                    )),
            );
            return Found::Reported;
        }
        let (comp, fname) = match name.split_once('.') {
            Some((c, f)) => (Some(c), f),
            None => (None, name),
        };
        let theirs: Vec<(usize, &DepFn)> = deps
            .iter()
            .enumerate()
            .filter(|(_, d)| d.module == module)
            .collect();
        let found: Vec<usize> = theirs
            .iter()
            .filter(|(_, d)| d.name == fname && comp.is_none_or(|c| d.component == c))
            .map(|(i, _)| *i)
            .collect();
        match found.as_slice() {
            [one] => return Found::Dep(*one),
            [] => {
                let close = closest(fname, theirs.iter().map(|(_, d)| d.name.as_str()));
                let d = Diagnostic::error(
                    "P0480",
                    at,
                    format!("`{module}` has no `pub` function `{name}`"),
                );
                say(match close {
                    Some(c) => d
                        .help(format!("Did you mean `{c}`? {BOTH_WAYS}"))
                        .fix(format!("Use {module}:{c}"), at, format!("{module}:{c}")),
                    None => d.help(format!(
                        "A brain file names another mod's function when one of its `pub` components makes it `pub`. {BOTH_WAYS}"
                    )),
                });
            }
            [first, second, ..] => {
                let (a, b) = (&deps[*first].component, &deps[*second].component);
                say(Diagnostic::error(
                    "P0481",
                    at,
                    format!(
                        "`{fname}` is on both `{a}` and `{b}` of `{module}`: write `Script(\"{module}:{a}.{fname}\")`"
                    ),
                )
                .fix(
                    format!("Use {module}:{a}.{fname}"),
                    at,
                    format!("{module}:{a}.{fname}"),
                ));
            }
        }
        return Found::Reported;
    }
    // `Magpie.shininess`: always accepted.
    if let Some((comp, name)) = written.split_once('.') {
        let Some(&ci) = comps.iter().find(|&&ci| components[ci].name == comp) else {
            let close = closest(comp, comps.iter().map(|&ci| components[ci].name.as_str()));
            let d = Diagnostic::error("P0480", at, format!("this mod has no component `{comp}`"));
            say(match close {
                Some(c) => d.help(format!("Did you mean `{c}`? {BOTH_WAYS}")),
                None => d.help(BOTH_WAYS),
            });
            return Found::Reported;
        };
        let c = &components[ci];
        if let Some(m) = member_of(c, name) {
            return Found::Member(ci, m);
        }
        let d = Diagnostic::error("P0480", at, format!("`{comp}` has no `{name}`"));
        say(match closest(name, names_of(c)) {
            Some(close) => d.help(format!("Did you mean `{close}`? {BOTH_WAYS}")).fix(
                format!("Use {comp}.{close}"),
                at,
                format!("{comp}.{close}"),
            ),
            None => d.help(BOTH_WAYS),
        });
        return Found::Reported;
    }
    let found: Vec<(usize, HookMember)> = comps
        .iter()
        .filter_map(|&ci| member_of(&components[ci], written).map(|m| (ci, m)))
        .collect();
    match found.as_slice() {
        [one] => Found::Member(one.0, one.1),
        [] => {
            // The closest name of any component, and the script that has it.
            let all: Vec<(&str, &str)> = comps
                .iter()
                .flat_map(|&ci| {
                    let c = &components[ci];
                    names_of(c).map(move |n| (n, c.file.as_str()))
                })
                .collect();
            let best = closest(written, all.iter().map(|(n, _)| *n))
                .and_then(|close| all.iter().find(|(n, _)| *n == close).copied());
            say(match best {
                Some((close, script)) => Diagnostic::error(
                    "P0480",
                    at,
                    format!("{} has no `{written}`.", file_name(script)),
                )
                .help(format!("Did you mean `{close}`? {BOTH_WAYS}"))
                .fix(format!("Use {close}"), at, close.to_string()),
                None => Diagnostic::error(
                    "P0480",
                    at,
                    format!("no script of this mod has `{written}`."),
                )
                .help(BOTH_WAYS),
            });
            Found::Reported
        }
        [first, second, ..] => {
            let (a, b) = (&components[first.0].name, &components[second.0].name);
            say(Diagnostic::error(
                "P0481",
                at,
                format!(
                    "`{written}` is on both `{a}` and `{b}`: write `Script(\"{a}.{written}\")`"
                ),
            )
            .fix(format!("Use {a}.{written}"), at, format!("{a}.{written}")));
            Found::Reported
        }
    }
}

/// `world.Seasons.grazing_factor`'s `Seasons.grazing_factor`: a function of one of
/// the mod's components, which the hook calls on the world's carrier [H2]. A world
/// component's setting or `var`, and a task on one, are refused as not built: a
/// hook reads another entity's vars only through a function, and a world task
/// would wait on the world's carrier, not the creature.
fn resolve_world(
    place: &Place<'_>,
    rest: &str,
    components: &[ComponentSig],
    comps: &[usize],
    out: &mut Vec<(String, Diagnostic)>,
) -> Found {
    let written = place.slot.name.as_str();
    let at = place.slot.range;
    let mut say = |d: Diagnostic| out.push((place.file.to_string(), d.in_file(place.file)));
    let Some((comp, name)) = rest.split_once('.') else {
        say(Diagnostic::error(
            "P0480",
            at,
            format!("`{written}` names no function: a world component's is `world.<Component>.<function>`"),
        )
        .help(BOTH_WAYS));
        return Found::Reported;
    };
    let Some(&ci) = comps.iter().find(|&&ci| components[ci].name == comp) else {
        let close = closest(comp, comps.iter().map(|&ci| components[ci].name.as_str()));
        let d = Diagnostic::error("P0480", at, format!("this mod has no component `{comp}`"));
        say(match close {
            Some(c) => d.help(format!("Did you mean `{c}`? {BOTH_WAYS}")).fix(
                format!("Use world.{c}.{name}"),
                at,
                format!("world.{c}.{name}"),
            ),
            None => d.help(BOTH_WAYS),
        });
        return Found::Reported;
    };
    let c = &components[ci];
    match member_of(c, name) {
        Some(HookMember::Fn(fi)) => {
            if place.slot.shape == SlotShape::Task {
                say(Diagnostic::error(
                    "P0484",
                    at,
                    format!("a world component's task (`{written}`) isn't built in this compiler yet"),
                )
                .help("a task runs on the creature: name a function of one of the creature's components"));
                return Found::Reported;
            }
            Found::World(ci, fi)
        }
        Some(HookMember::Setting(_) | HookMember::Var(_)) => {
            say(Diagnostic::error(
                "P0484",
                at,
                format!("a world component's setting or `var` (`{written}`) isn't built as a hook in this compiler yet"),
            )
            .help(format!("give it from a function of `{comp}` and name that function")));
            Found::Reported
        }
        None => {
            let fns = c.fns.iter().filter(|f| own_fn(f)).map(|f| f.name.as_str());
            let d = Diagnostic::error("P0480", at, format!("`{comp}` has no function `{name}`"));
            say(match closest(name, fns) {
                Some(close) => d.help(format!("Did you mean `{close}`? {BOTH_WAYS}")).fix(
                    format!("Use world.{comp}.{close}"),
                    at,
                    format!("world.{comp}.{close}"),
                ),
                None => d.help(BOTH_WAYS),
            });
            Found::Reported
        }
    }
}

/// Whether member `m` of `c` fits `place`'s shape: an error at the brain file's name
/// when it is the wrong kind of thing, or at the script when its signature is
/// wrong. True when the hook is recorded.
fn fits(
    place: &Place<'_>,
    c: &ComponentSig,
    m: HookMember,
    prelude: &HostPrelude,
    out: &mut Vec<(String, Diagnostic)>,
) -> bool {
    let shape = place.slot.shape;
    let written = place.slot.name.as_str();
    let outcome = prelude.host_ty("Outcome");
    let (where_, need) = place_words(shape, place.gives_candidates);
    let wrong = |is: String, out: &mut Vec<(String, Diagnostic)>| {
        out.push((
            place.file.to_string(),
            Diagnostic::error(
                "P0482",
                place.slot.range,
                format!("`{written}` {is}, but here it is {where_}: {need}."),
            )
            .in_file(place.file),
        ));
        false
    };
    let f = match m {
        HookMember::Fn(fi) => &c.fns[fi],
        HookMember::Setting(si) => {
            let ty = c.settings[si].ty;
            if ty.is_error() {
                return false;
            }
            if shape == SlotShape::Target && targetable(ty, place.gives_candidates) {
                return true;
            }
            return wrong("is a setting".into(), out);
        }
        HookMember::Var(vi) => {
            let ty = c.vars[vi].ty;
            if ty.is_error() {
                return false;
            }
            if shape == SlotShape::Target && targetable(ty, place.gives_candidates) {
                return true;
            }
            return wrong("is a `var`".into(), out);
        }
    };
    // A type already reported where it is written.
    if f.ret.is_error() || f.params.iter().any(|p| p.ty.is_error()) {
        return false;
    }
    let ok = match shape {
        SlotShape::Score => matches!(f.ret, Ty::Int | Ty::Float) || f.ret.is_quantity(),
        SlotShape::Condition => f.ret == Ty::Bool,
        SlotShape::Target => targetable(f.ret, place.gives_candidates),
        SlotShape::Task => Some(f.ret) == outcome,
        SlotShape::Event => false,
    };
    if !ok {
        let is = if f.ret == Ty::Unit {
            "gives nothing back".to_string()
        } else {
            let mut is = format!("returns `{}`", type_name(prelude, f.ret));
            if let Some(other) = shape_of_result(f.ret, outcome).filter(|s| *s != shape) {
                is.push_str(&format!(", so it is {}", other.a()));
            }
            is
        };
        return wrong(is, out);
    }
    let script = |d: Diagnostic| (c.file.clone(), d.in_file(&c.file));
    let brain_file = file_name(place.file);
    let what = shape.a();
    // A score is a plain number [H3].
    if shape == SlotShape::Score && f.ret.is_quantity() {
        out.push(script(
            Diagnostic::error(
                "P0485",
                f.ret_range,
                format!(
                    "`{}` is a consideration ({brain_file}): a score is a plain number, and this is {}",
                    f.name,
                    a_type(prelude, f.ret)
                ),
            )
            .help("make it plain first: `distance / 1m`"),
        ));
        return false;
    }
    // What it is given: nothing, or the place's candidate.
    if let Some(extra) = f.params.get(1) {
        out.push(script(Diagnostic::error(
            "P0486",
            extra.name_range,
            format!(
                "`{}` is {what} ({brain_file}): the brain gives it one value at most, its target",
                f.name
            ),
        )));
        return false;
    }
    if let Some(p) = f.params.first() {
        let given = if place.gives_candidates {
            Candidate::None
        } else {
            place.candidate
        };
        let drop = prelude.host_ty("ItemDrop");
        let fine = match given {
            Candidate::None => false,
            Candidate::Entity => p.ty == Ty::Entity,
            Candidate::Drop => p.ty == Ty::Entity || Some(p.ty) == drop,
        };
        if !fine {
            let why = match given {
                Candidate::None if place.gives_candidates => {
                    "it gives the activity's targets, so it takes nothing".to_string()
                }
                Candidate::None => "its activity has no targets, so it takes nothing".to_string(),
                Candidate::Entity => format!(
                    "it is given its target, an `Entity`, and this is {}",
                    a_type(prelude, p.ty)
                ),
                Candidate::Drop => format!(
                    "it is given the drop its brain noticed, an `ItemDrop` or an `Entity`, and this is {}",
                    a_type(prelude, p.ty)
                ),
            };
            out.push(script(Diagnostic::error(
                "P0486",
                p.name_range,
                format!("`{}` is {what} ({brain_file}): {why}", f.name),
            )));
            return false;
        }
    }
    true
}

/// Every `Script("…")` of the mod's brain files against its components, both ways
/// [H2]: each name is something a component has, of the shape its place needs.
/// Each component learns the brains that name it and its hooks.
pub fn check_mod(
    prelude: &HostPrelude,
    assets: &Assets,
    components: &mut [ComponentSig],
    deps: &[DepFn],
) -> Vec<(String, Diagnostic)> {
    let mut out = Vec::new();
    let brains: Vec<&BrainDef> = assets.brains().collect();
    let trees: Vec<&TreeDef> = assets.trees().collect();
    if brains.is_empty() && trees.is_empty() {
        return out;
    }
    // Each brain as the creatures that run it have it: its parents merged in
    // [H2; shared and parent brains checked per creature].
    let merged: Vec<MergedBrain<'_>> = brains
        .iter()
        .filter_map(|b| crate::brains::merged(assets, &b.key))
        .collect();
    let running: Vec<Vec<String>> = merged
        .iter()
        .map(|m| archetypes_running(assets, &m.key))
        .collect();
    let mut places: Vec<Place<'_>> = Vec::new();
    // Each `Script` once, in the order the files write them: a brain's, then a
    // state tree's.
    for b in &brains {
        for slot in &b.slots {
            places.push(Place {
                slot,
                file: &b.file,
                brains: vec![b.key.clone()],
                candidate: Candidate::None,
                gives_candidates: slot.shape == SlotShape::Target && slot.activity.is_some(),
                runs: Vec::new(),
            });
        }
    }
    let first_tree = places.len();
    for t in &trees {
        for slot in &t.slots {
            places.push(Place {
                slot,
                file: &t.file,
                brains: Vec::new(),
                candidate: Candidate::Entity,
                gives_candidates: false,
                runs: Vec::new(),
            });
        }
    }
    let at = |places: &[Place<'_>], file: &str, slot: &Slot| {
        places
            .iter()
            .position(|p| p.file == file && p.slot.range == slot.range)
    };
    // A brain's `Script` serves every brain whose merge keeps it: what it is given is
    // its activity's target in each.
    let mut given: Vec<Option<Candidate>> = vec![None; places.len()];
    for (m, archetypes) in merged.iter().zip(&running) {
        for (file, slot) in &m.slots {
            let Some(i) = at(&places, file, slot) else {
                continue;
            };
            let p = &mut places[i];
            if !p.brains.contains(&m.key) {
                p.brains.push(m.key.clone());
            }
            for a in archetypes {
                p.runs.push((a.clone(), m.key.clone()));
            }
            let c = slot
                .activity
                .as_deref()
                .and_then(|id| m.activity(id))
                .map_or(Candidate::None, |a| candidate_of_merged(m, a));
            given[i] = Some(given[i].map_or(c, |had| merge(had, c)));
        }
    }
    // A state tree's serves the brains whose activities run it.
    for t in &trees {
        let mut runs: Vec<String> = Vec::new();
        let mut archetypes: Vec<(String, String)> = Vec::new();
        let mut candidate: Option<Candidate> = None;
        for (m, by) in merged.iter().zip(&running) {
            for a in m.activities.iter().filter(|a| a.tree == t.key) {
                if !runs.contains(&m.key) {
                    runs.push(m.key.clone());
                    archetypes.extend(by.iter().map(|x| (x.clone(), m.key.clone())));
                }
                let c = candidate_of_merged(m, a);
                candidate = Some(candidate.map_or(c, |had| merge(had, c)));
            }
        }
        for slot in &t.slots {
            let Some(i) = at(&places[first_tree..], &t.file, slot) else {
                continue;
            };
            let p = &mut places[first_tree + i];
            p.brains = runs.clone();
            p.runs = archetypes.clone();
            // A tree no brain of the mod runs: any entity.
            given[first_tree + i] = Some(candidate.unwrap_or(Candidate::Entity));
        }
    }
    for (p, g) in places.iter_mut().zip(given) {
        if let Some(g) = g {
            p.candidate = g;
        }
        p.runs.sort();
        p.runs.dedup();
    }
    let comps: Vec<usize> = (0..components.len())
        .filter(|&i| components[i].is_component())
        .collect();
    let mut found: Vec<(usize, HookUse, Vec<String>)> = Vec::new();
    let mut heard: Vec<(usize, usize, String, Vec<String>)> = Vec::new();
    for place in &places {
        // An event the brain hears [H6]: one a component declares.
        if place.slot.shape == SlotShape::Event {
            if let Some((ci, ei)) = resolve_event(place, components, &comps, &mut out) {
                on_each_creature(place, prelude, assets, &components[ci].name, &mut out);
                heard.push((ci, ei, place.slot.name.clone(), place.brains.clone()));
            }
            continue;
        }
        let (ci, m, world) = match resolve(place, prelude, components, &comps, deps, &mut out) {
            Found::Member(ci, m) => {
                on_each_creature(place, prelude, assets, &components[ci].name, &mut out);
                (ci, m, false)
            }
            Found::World(ci, fi) => (ci, HookMember::Fn(fi), true),
            Found::Dep(i) => {
                on_each_creature(place, prelude, assets, &deps[i].component, &mut out);
                fits_dep(place, &deps[i], prelude, &mut out);
                continue;
            }
            Found::Reported => continue,
        };
        if fits(place, &components[ci], m, prelude, &mut out) {
            found.push((
                ci,
                HookUse {
                    written: place.slot.name.clone(),
                    member: m,
                    shape: place.slot.shape,
                    file: place.file.to_string(),
                    brain: place.brains.first().cloned(),
                    candidate: place.candidate,
                    line: place.slot.line,
                    world,
                },
                place.brains.clone(),
            ));
        }
    }
    for (ci, hook, brains) in found {
        let c = &mut components[ci];
        // A world component is the world's, not the creature's: its brains are
        // those of the creatures it is on.
        for b in brains.into_iter().filter(|_| !hook.world) {
            if !c.brains.contains(&b) {
                c.brains.push(b);
            }
        }
        c.hooks.push(hook);
    }
    for (ci, ei, written, brains) in heard {
        let c = &mut components[ci];
        for b in brains {
            if !c.brains.contains(&b) {
                c.brains.push(b);
            }
        }
        if !c
            .brain_events
            .iter()
            .any(|(e, w)| *e == ei && *w == written)
        {
            c.brain_events.push((ei, written));
        }
    }
    out
}

/// The event an impulse's or a transition's `Event([Script("…")])` names [H6]: one
/// a component of the mod declares, `Magpie.spooked` when two do. An error at the
/// name when there is none, or it is a world component's or another mod's, which
/// this compiler doesn't build.
fn resolve_event(
    place: &Place<'_>,
    components: &[ComponentSig],
    comps: &[usize],
    out: &mut Vec<(String, Diagnostic)>,
) -> Option<(usize, usize)> {
    let written = place.slot.name.as_str();
    let at = place.slot.range;
    let mut say = |d: Diagnostic| out.push((place.file.to_string(), d.in_file(place.file)));
    if written.starts_with("world.") || written.contains(':') {
        let whose = if written.contains(':') {
            "another mod's"
        } else {
            "a world component's"
        };
        say(Diagnostic::error(
            "P0484",
            at,
            format!("a brain hearing {whose} event (`{written}`) isn't built in this compiler yet"),
        )
        .help("name an event a component of this mod declares, or remember something: `brain.remember(@game:kind, value: …)` wakes the creature too"));
        return None;
    }
    let events_of = |ci: usize| components[ci].events.iter().map(|e| e.name.as_str());
    if let Some((comp, name)) = written.split_once('.') {
        let Some(&ci) = comps.iter().find(|&&ci| components[ci].name == comp) else {
            let close = closest(comp, comps.iter().map(|&ci| components[ci].name.as_str()));
            let d = Diagnostic::error("P0480", at, format!("this mod has no component `{comp}`"));
            say(match close {
                Some(c) => d.help(format!("Did you mean `{c}`? {BOTH_WAYS}")),
                None => d.help(BOTH_WAYS),
            });
            return None;
        };
        if let Some(ei) = components[ci].events.iter().position(|e| e.name == name) {
            return Some((ci, ei));
        }
        let d = Diagnostic::error("P0480", at, format!("`{comp}` has no event `{name}`"));
        say(match closest(name, events_of(ci)) {
            Some(close) => d.help(format!("Did you mean `{close}`? {BOTH_WAYS}")).fix(
                format!("Use {comp}.{close}"),
                at,
                format!("{comp}.{close}"),
            ),
            None => d.help(format!(
                "An impulse hears an `event` the component declares. {BOTH_WAYS}"
            )),
        });
        return None;
    }
    let found: Vec<(usize, usize)> = comps
        .iter()
        .filter_map(|&ci| {
            components[ci]
                .events
                .iter()
                .position(|e| e.name == written)
                .map(|ei| (ci, ei))
        })
        .collect();
    match found.as_slice() {
        [one] => Some(*one),
        [] => {
            let all: Vec<&str> = comps.iter().flat_map(|&ci| events_of(ci)).collect();
            let d = Diagnostic::error(
                "P0480",
                at,
                format!("no script of this mod declares an event `{written}`."),
            );
            say(match closest(written, all.iter().copied()) {
                Some(close) => d
                    .help(format!("Did you mean `{close}`? {BOTH_WAYS}"))
                    .fix(format!("Use {close}"), at, close.to_string()),
                None => d.help(format!(
                    "An impulse hears an `event` a component declares: `event spooked()`. {BOTH_WAYS}"
                )),
            });
            None
        }
        [first, second, ..] => {
            let (a, b) = (&components[first.0].name, &components[second.0].name);
            say(Diagnostic::error(
                "P0481",
                at,
                format!(
                    "`{written}` is an event of both `{a}` and `{b}`: write `Script(\"{a}.{written}\")`"
                ),
            )
            .fix(format!("Use {a}.{written}"), at, format!("{a}.{written}")));
            None
        }
    }
}

// ---- What the compiler makes for a hook --------------------------------------------

/// The functions the compiler makes for the targets a brain names that are a
/// setting or a `var` [H2, 1.4]: `Script("nest")` answers the setting's value, read
/// when the brain asks. Each is component `ci`'s, named as a function of it would be
/// (`Magpie.nest`: a component's members have one name each), takes nothing, and
/// gives the member's value.
///
/// And for a world component's function a brain names (`world.Seasons.grazing_factor`)
/// [H2]: a function that calls it on the world's carrier, as
/// `world.Seasons.grazing_factor()` in a score would, handing on the brain's entity
/// when it takes one. It is named as the brain file writes it, a name no function of
/// a component can have, and kept with the world component.
///
/// And for each `Script` the mod's data names in a dependency's struct
/// ([`HostPrelude::scripts_offered`]): the same function, which the mod offers for
/// the dependency's call through the engine (`calls.call-script`) [Q1; the owner's
/// decision, 2026-12-05].
pub fn target_getters(
    prelude: &HostPrelude,
    components: &[ComponentSig],
) -> Vec<(usize, crate::thir::TypedBody)> {
    use crate::thir::{BodyKind, Expr, ExprKind, Local, LocalId, Stmt, TypedBody};
    let mut out = Vec::new();
    for (ci, c) in components.iter().enumerate() {
        let mut made: Vec<String> = Vec::new();
        for h in &c.hooks {
            let at = c.name_range;
            let body = |qualified: String, locals, params, ty, kind| TypedBody {
                qualified,
                component: c.name.clone(),
                component_index: ci as u16,
                kind: BodyKind::Fn,
                event: String::new(),
                locals,
                params,
                ret: ty,
                fails: None,
                stmts: vec![Stmt::Return {
                    value: Some(Expr {
                        kind,
                        ty,
                        range: at,
                    }),
                    range: at,
                }],
                range: at,
                header: at,
            };
            if h.world {
                let HookMember::Fn(fi) = h.member else {
                    continue;
                };
                let qualified = world_hook_name(&c.name, &c.fns[fi].name);
                if made.contains(&qualified) {
                    continue;
                }
                let Some(call) = world_call(prelude, c, ci, fi, at) else {
                    continue;
                };
                made.push(qualified.clone());
                let f = &c.fns[fi];
                let locals: Vec<Local> = f
                    .params
                    .iter()
                    .map(|p| Local {
                        name: p.name.clone(),
                        ty: p.ty,
                        mutable: false,
                        range: at,
                    })
                    .collect();
                let params = (0..locals.len() as u32).map(LocalId).collect();
                out.push((ci, body(qualified, locals, params, f.ret, call)));
                continue;
            }
            let (name, ty, kind) = match h.member {
                HookMember::Setting(si) => {
                    let s = &c.settings[si];
                    (s.name.as_str(), s.ty, ExprKind::Setting(si))
                }
                HookMember::Var(vi) => {
                    let v = &c.vars[vi];
                    (v.name.as_str(), v.ty, ExprKind::Var(vi))
                }
                HookMember::Fn(_) => continue,
            };
            let qualified = format!("{}.{name}", c.name);
            if made.contains(&qualified) {
                continue;
            }
            made.push(qualified.clone());
            out.push((ci, body(qualified, Vec::new(), Vec::new(), ty, kind)));
        }
        for (_, sci, fi) in crate::data::script_targets(&prelude.scripts_offered, components) {
            if sci != ci {
                continue;
            }
            let at = c.name_range;
            let qualified = world_hook_name(&c.name, &c.fns[fi].name);
            if made.contains(&qualified) {
                continue;
            }
            let Some(call) = world_call(prelude, c, ci, fi, at) else {
                continue;
            };
            made.push(qualified.clone());
            let f = &c.fns[fi];
            let locals: Vec<Local> = f
                .params
                .iter()
                .map(|p| Local {
                    name: p.name.clone(),
                    ty: p.ty,
                    mutable: false,
                    range: at,
                })
                .collect();
            let params = (0..locals.len() as u32).map(LocalId).collect();
            out.push((
                ci,
                TypedBody {
                    qualified,
                    component: c.name.clone(),
                    component_index: ci as u16,
                    kind: BodyKind::Fn,
                    event: String::new(),
                    locals,
                    params,
                    ret: f.ret,
                    fails: None,
                    stmts: vec![Stmt::Return {
                        value: Some(Expr {
                            kind: call,
                            ty: f.ret,
                            range: at,
                        }),
                        range: at,
                    }],
                    range: at,
                    header: at,
                },
            ));
        }
    }
    out
}

/// The name of the function the compiler makes for a world component's function a
/// brain names: `world.Seasons.grazing_factor`, as the brain file writes it [H2].
pub fn world_hook_name(component: &str, function: &str) -> String {
    format!("world.{component}.{function}")
}

/// `world.<c>.<fi>(…)` with the made function's parameters, as code writes it: the
/// component on the world's carrier (`world.carrier`), called as any component's
/// function on another entity is. None on a host whose world has no carrier.
fn world_call(
    prelude: &HostPrelude,
    c: &ComponentSig,
    ci: usize,
    fi: usize,
    at: TextRange,
) -> Option<crate::thir::ExprKind> {
    use crate::thir::{Expr, ExprKind, LocalId};
    let world = prelude.global("world")?;
    let carrier = prelude.member(world.result, "carrier")?;
    let world = Expr {
        kind: ExprKind::HostCall {
            binding: world.id,
            receiver: Box::new(Expr {
                kind: ExprKind::Error,
                ty: Ty::Unit,
                range: at,
            }),
            args: Vec::new(),
            missing: None,
        },
        ty: world.result,
        range: at,
    };
    let on = Expr {
        kind: ExprKind::HostCall {
            binding: carrier.id,
            receiver: Box::new(world),
            args: Vec::new(),
            missing: None,
        },
        ty: Ty::Entity,
        range: at,
    };
    let f = &c.fns[fi];
    let args = f
        .params
        .iter()
        .enumerate()
        .map(|(i, p)| Expr {
            kind: ExprKind::Local(LocalId(i as u32)),
            ty: p.ty,
            range: at,
        })
        .collect();
    Some(ExprKind::RemoteCall {
        entity: Box::new(on),
        component: ci as u16,
        func: fi,
        qualified: f.qualified.clone(),
        args,
        fails: f.fails,
        waits: None,
    })
}
