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
    /// The activity it belongs to, by key: a consideration's, or an activity's
    /// `targets`. None in a state tree.
    pub activity: Option<String>,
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
