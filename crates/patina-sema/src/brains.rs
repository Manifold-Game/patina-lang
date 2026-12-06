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
//!
//! The checks both ways are Manifold's (`patina-manifold`'s dialect): what each
//! `Script(…)` names, what each component learns of its brains, and the getters the
//! compiler makes for a target.
// bridge(stage 4): these definition types move to the host with the checker's
// memory and script rules that still read them.

use patina_syntax::TextRange;

use crate::items::Assets;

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

pub use crate::diag::file_name;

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

// ---- What a component learns of the brain files [H2] -------------------------------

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
