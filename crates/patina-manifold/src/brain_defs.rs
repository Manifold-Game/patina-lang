//! A mod's brain files, read for the checker [H1, H2, H6]: each brain's key,
//! memories, the memory kinds its `Items` senses write, its activities (key,
//! tree and where their candidates come from), each state tree's key, every
//! `Script("…")` with the shape its place expects, and the memory kinds data
//! declares. Everything else in the files is the engine's to read, so a file the
//! compiler reads may still be one the engine refuses (the example corpus's brain
//! is written in the design's form).
//!
//! The engine reads brains from `data/brains/`, state trees from
//! `data/state_trees/` and memory kinds from `data/memories/`, one value or one
//! list a file. The corpus writes them together (`magpie.brain.ron` holds a
//! `Brain` and a `StateTree`). Both read the same here: a file is any sequence
//! of `Brain(…)`, `StateTree(…)` and `MemoryKind(…)` values, alone or in lists.
//!
//! **Where a `Script` stands** says its shape, as the engine's brain compiler
//! reads it: the field the value is given to, or the constructor around it. The
//! host description lists these places and their shapes (`exports.brain_hooks.
//! slots`, E12), by their path in the brain's schema (`Consideration.input`,
//! `Task.MoveTo.target`, `Cond.All`): [`Slots`]. The compiler keeps no list of its
//! own.

use patina_sema::brains::{
    ActivityDef, BrainData, BrainDef, MemoryKindDef, MemoryType, Slot, SlotShape, TargetSource,
    TreeDef,
};
use patina_syntax::TextRange;

use crate::ron::{self, Tok, Token};

/// The memory kinds the engine itself declares (`manifold-ai`'s data: what its
/// perception and execution write), which any brain may list.
pub const ENGINE_KINDS: [(&str, MemoryType); 2] = [
    ("manifold:last_hurt_by", MemoryType::Entity),
    ("manifold:unreachable", MemoryType::EntityList(4)),
];

/// Add the engine's own memory kinds to `assets`.
pub fn add_engine_kinds(assets: &mut patina_sema::Assets) {
    for (key, value) in ENGINE_KINDS {
        assets.add_memory_kind(MemoryKindDef {
            key: key.to_string(),
            file: String::new(),
            key_range: TextRange::new(0, 0),
            value,
            persist: false,
        });
    }
}

/// Whether a mod's file (as the mod names it) is one the engine reads brains,
/// state trees or memory kinds from.
pub fn is_brain_file(path: &str) -> bool {
    ["data/brains/", "data/state_trees/", "data/memories/"]
        .iter()
        .any(|d| path.starts_with(d))
}

/// Where a `Script` may stand in a brain file and the shape each place expects,
/// as the host lists them (`exports.brain_hooks.slots`, E12): each place by its
/// path in the brain's schema. A path ends in a field (`Consideration.input`; a
/// variant before it, `Task.MoveTo.target`, is the constructor the field belongs
/// to) or in a constructor a script stands inside (`Cond.All`, `Trigger.Event`).
/// A brain file writes a struct's fields without its type's name, so a path of a
/// type and a field matches that field in any value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Slots {
    places: Vec<(Vec<String>, SlotShape)>,
}

fn capitalized(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_uppercase())
}

impl Slots {
    /// The host's table. A place of a shape this compiler doesn't know is left out.
    pub fn of(hooks: &patina_host::description::BrainHooks) -> Slots {
        let places = hooks
            .slots
            .iter()
            .filter_map(|(path, shape)| {
                let shape = match shape.as_str() {
                    "score" => SlotShape::Score,
                    "condition" => SlotShape::Condition,
                    "target" => SlotShape::Target,
                    "task" => SlotShape::Task,
                    "event" => SlotShape::Event,
                    _ => return None,
                };
                Some((path.clone(), shape))
            })
            .collect();
        Slots { places }
    }

    /// The shape of a `Script` standing inside constructor `ctor`.
    fn in_ctor(&self, ctor: &str) -> Option<SlotShape> {
        self.places
            .iter()
            .find(|(p, _)| p.len() >= 2 && p.last().is_some_and(|l| l == ctor) && capitalized(ctor))
            .map(|(_, s)| *s)
    }

    /// The shape of a `Script` given to field `field` of a value built with
    /// constructor `ctor` (none for a bare tuple).
    fn at_field(&self, field: &str, ctor: Option<&str>) -> Option<SlotShape> {
        let named = |p: &&(Vec<String>, SlotShape)| p.0.last().is_some_and(|l| l == field);
        // A variant's field first: `Task.MoveTo.target` when the value is a `MoveTo`.
        self.places
            .iter()
            .filter(named)
            .find(|(p, _)| p.len() == 3 && ctor == Some(p[1].as_str()))
            .or_else(|| self.places.iter().filter(named).find(|(p, _)| p.len() == 2))
            .map(|(_, s)| *s)
    }
}

fn range(t: &Token) -> TextRange {
    TextRange::new(t.start as u32, t.end as u32)
}

/// One open bracket, as the walk sees it.
struct Frame {
    /// The name written before it: `MoveTo`, `Some`, `Event`; none for a tuple, a
    /// list or a map.
    ctor: Option<String>,
    /// The field it is the value of, in the bracket around it.
    field_at_open: Option<String>,
    /// The field whose value is being read inside it now.
    field: Option<String>,
}

/// Every `Script("…")` in `toks[span]`, with its shape and its name's token.
fn scripts(toks: &[Token], span: std::ops::Range<usize>, slots: &Slots) -> Vec<(usize, SlotShape)> {
    let mut out = Vec::new();
    let mut stack: Vec<Frame> = Vec::new();
    let mut i = span.start;
    while i < span.end {
        let t = &toks[i];
        match &t.tok {
            Tok::Punct('(' | '[' | '{') => {
                let ctor = match i.checked_sub(1).map(|p| &toks[p].tok) {
                    Some(Tok::Ident(name)) => Some(name.clone()),
                    _ => None,
                };
                let field_at_open = stack.last().and_then(|f| f.field.clone());
                stack.push(Frame {
                    ctor,
                    field_at_open,
                    field: None,
                });
            }
            Tok::Punct(')' | ']' | '}') => {
                stack.pop();
            }
            Tok::Punct(',') => {
                if let Some(f) = stack.last_mut() {
                    f.field = None;
                }
            }
            Tok::Ident(name)
                if toks.get(i + 1).is_some_and(|n| n.punct(':'))
                    && !toks.get(i + 2).is_some_and(|n| n.punct(':')) =>
            {
                if let Some(f) = stack.last_mut() {
                    f.field = Some(name.clone());
                }
            }
            Tok::Ident(name)
                if name == "Script"
                    && toks.get(i + 1).is_some_and(|n| n.punct('('))
                    && toks.get(i + 2).is_some_and(|n| n.text().is_some()) =>
            {
                if let Some(shape) = shape_here(&stack, slots) {
                    out.push((i + 2, shape));
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// The shape of a `Script` standing where `stack` is open, by the host's places.
fn shape_here(stack: &[Frame], slots: &Slots) -> Option<SlotShape> {
    // Inside a constructor that is a place (`All(…)`, `Event(…)`), out to the
    // nearest field.
    for f in stack.iter().rev() {
        if let Some(shape) = f.ctor.as_deref().and_then(|c| slots.in_ctor(c)) {
            return Some(shape);
        }
        if f.field.is_some() {
            break;
        }
    }
    // The field it is given to: the innermost one, through `Some(…)`, lists and
    // tuples, and the constructor of the value the field is in.
    let top = stack.last()?;
    let (field, ctor) = match &top.field {
        Some(f) => (f.clone(), top.ctor.clone()),
        None => {
            let mut at = stack.len() - 1;
            loop {
                if let Some(f) = &stack[at].field_at_open {
                    break (f.clone(), stack[at.checked_sub(1)?].ctor.clone());
                }
                at = at.checked_sub(1)?;
            }
        }
    };
    slots.at_field(&field, ctor.as_deref())
}

/// The index just past the bracketed value whose opening bracket is `toks[at]`.
fn close_of(toks: &[Token], at: usize) -> usize {
    let depth = toks[at].depth;
    toks[at + 1..]
        .iter()
        .position(|t| t.depth == depth && matches!(t.tok, Tok::Punct(')' | ']' | '}')))
        .map_or(toks.len(), |i| at + 1 + i + 1)
}

/// The values of the file: `(name, index of the name, end)` for each `Name(…)`
/// at the top, or one bracket into a list the file is.
fn entries(toks: &[Token]) -> Vec<(String, usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        let t = &toks[i];
        let top = t.depth == 0 || (t.depth == 1 && t.outer == Some('['));
        if top
            && let Tok::Ident(name) = &t.tok
            && toks.get(i + 1).is_some_and(|n| n.punct('('))
        {
            let end = close_of(toks, i + 1);
            out.push((name.clone(), i, end));
            i = end;
            continue;
        }
        i += 1;
    }
    out
}

/// The index of the value of field `name` standing directly in the bracket opened
/// at `open` (within `..end`).
fn field_at(toks: &[Token], open: usize, end: usize, name: &str) -> Option<usize> {
    let depth = toks[open].depth + 1;
    (open + 1..end.saturating_sub(1)).find_map(|i| {
        (toks[i].depth == depth && toks[i].ident(name) && toks.get(i + 1)?.punct(':'))
            .then_some(i + 2)
    })
}

/// The index of the first `field:` anywhere inside `open..end`, at any depth.
fn field_anywhere(toks: &[Token], open: usize, end: usize, name: &str) -> Option<usize> {
    (open + 1..end.saturating_sub(1))
        .find_map(|i| (toks[i].ident(name) && toks.get(i + 1)?.punct(':')).then_some(i + 2))
}

/// The items one bracket into the list opened at `at`: each item's first index
/// and end.
fn list_items(toks: &[Token], at: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    if !toks.get(at).is_some_and(|t| t.punct('[')) {
        return out;
    }
    let end = close_of(toks, at);
    let inner = toks[at].depth + 1;
    let mut i = at + 1;
    while i < end - 1 {
        let t = &toks[i];
        if t.depth != inner || t.punct(',') {
            i += 1;
            continue;
        }
        // An item: a name and its bracket, a bracket, or one token.
        let stop = if matches!(t.tok, Tok::Punct('(' | '[' | '{')) {
            close_of(toks, i)
        } else if toks.get(i + 1).is_some_and(|n| n.punct('(')) {
            close_of(toks, i + 1)
        } else {
            i + 1
        };
        out.push((i, stop));
        i = stop;
    }
    out
}

/// The strings one bracket into the list opened at `at`.
fn list_strings(toks: &[Token], at: usize) -> Vec<(String, TextRange)> {
    list_items(toks, at)
        .into_iter()
        .filter_map(|(i, _)| toks[i].text().map(|s| (s.to_string(), range(&toks[i]))))
        .collect()
}

/// Everything in one brain file (`file`, as the mod names it), its `Script`s'
/// places read by the host's table.
pub fn read(file: &str, text: &str, places: &Slots) -> BrainData {
    let toks = ron::tokens(text);
    let mut data = BrainData::default();
    for (name, at, end) in entries(&toks) {
        let open = at + 1;
        let id = field_at(&toks, open, end, "id").and_then(|i| {
            let t = toks.get(i)?;
            Some((t.text()?.to_string(), range(t)))
        });
        let Some((key, key_range)) = id else { continue };
        match name.as_str() {
            "Brain" => data
                .brains
                .push(brain(file, &toks, open, end, key, key_range, places)),
            "StateTree" => {
                let slots = scripts(&toks, open..end, places)
                    .into_iter()
                    .map(|(i, shape)| slot(&toks, i, shape, None))
                    .collect();
                data.trees.push(TreeDef {
                    key,
                    file: file.to_string(),
                    key_range,
                    slots,
                });
            }
            "MemoryKind" => {
                let vi = field_at(&toks, open, end, "value");
                let value = match vi.and_then(|i| Some((i, toks.get(i)?))) {
                    Some((i, t)) => match &t.tok {
                        Tok::Ident(n) => match n.as_str() {
                            "Flag" => MemoryType::Flag,
                            "Int" => MemoryType::Int,
                            "Tick" => MemoryType::Tick,
                            "Number" => MemoryType::Number,
                            "Tag" => MemoryType::Tag,
                            "Position" => MemoryType::Position,
                            "Entity" => MemoryType::Entity,
                            "EntityList" => MemoryType::EntityList(
                                toks.get(i + 2)
                                    .map(|n| &text[n.start..n.end])
                                    .and_then(|s| s.parse::<u8>().ok())
                                    .unwrap_or(1),
                            ),
                            other => MemoryType::Unknown(other.to_string()),
                        },
                        _ => MemoryType::Unknown(String::new()),
                    },
                    None => MemoryType::Unknown(String::new()),
                };
                let persist = field_at(&toks, open, end, "persist")
                    .and_then(|i| toks.get(i))
                    .is_some_and(|t| t.ident("true"));
                data.memory_kinds.push(MemoryKindDef {
                    key,
                    file: file.to_string(),
                    key_range,
                    value,
                    persist,
                });
            }
            _ => {}
        }
    }
    // Each script's line, for messages in the scripts it names.
    let line = |r: TextRange| text[..r.start as usize].matches('\n').count() as u32 + 1;
    for s in data.brains.iter_mut().flat_map(|b| b.slots.iter_mut()) {
        s.line = line(s.range);
    }
    for s in data.trees.iter_mut().flat_map(|t| t.slots.iter_mut()) {
        s.line = line(s.range);
    }
    data
}

fn slot(toks: &[Token], name_at: usize, shape: SlotShape, activity: Option<String>) -> Slot {
    let t = &toks[name_at];
    Slot {
        name: t.text().unwrap_or_default().to_string(),
        shape,
        range: range(t),
        activity,
        line: 0,
    }
}

fn brain(
    file: &str,
    toks: &[Token],
    open: usize,
    end: usize,
    key: String,
    key_range: TextRange,
    places: &Slots,
) -> BrainDef {
    let memories = field_at(toks, open, end, "memories")
        .map(|at| list_strings(toks, at))
        .unwrap_or_default();
    // What the `Items` senses write: each holds a drop.
    let mut drop_memories = Vec::new();
    if let Some(at) = field_at(toks, open, end, "senses") {
        for (i, stop) in list_items(toks, at) {
            if toks[i].ident("Items")
                && let Some(w) = field_at(toks, i + 1, stop, "write")
                && let Some(key) = toks.get(w).and_then(Token::text)
            {
                drop_memories.push(key.to_string());
            }
        }
    }
    // The activities, wherever the brain's kind holds them.
    let mut activities = Vec::new();
    let mut spans: Vec<(usize, usize, String)> = Vec::new();
    let mut search = open;
    while let Some(at) = field_anywhere(toks, search, end, "activities") {
        if at >= end {
            break;
        }
        for (i, stop) in list_items(toks, at) {
            if !toks[i].punct('(') {
                continue;
            }
            let text_of = |name: &str| {
                field_at(toks, i, stop, name)
                    .and_then(|f| toks.get(f))
                    .and_then(Token::text)
                    .map(str::to_string)
            };
            let Some(id) = text_of("id") else { continue };
            let tree = text_of("tree").unwrap_or_default();
            let targets = match field_at(toks, i, stop, "targets").filter(|f| *f < stop) {
                None => TargetSource::None,
                Some(f) => match &toks[f].tok {
                    Tok::Ident(n) if n == "None" => TargetSource::None,
                    Tok::Ident(n) if n == "Owner" => TargetSource::Owner,
                    Tok::Ident(n) if n == "Memory" || n == "Script" => {
                        let inner = toks
                            .get(f + 2)
                            .and_then(Token::text)
                            .unwrap_or_default()
                            .to_string();
                        if n == "Memory" {
                            TargetSource::Memory(inner)
                        } else {
                            TargetSource::Script(inner)
                        }
                    }
                    Tok::Ident(n) => TargetSource::Other(n.clone()),
                    _ => TargetSource::Other(String::new()),
                },
            };
            spans.push((i, stop, id.clone()));
            activities.push(ActivityDef { id, tree, targets });
        }
        search = close_of(toks, at);
    }
    let slots = scripts(toks, open..end, places)
        .into_iter()
        .map(|(i, shape)| {
            let activity = spans
                .iter()
                .find(|(a, b, _)| *a <= i && i < *b)
                .map(|(_, _, id)| id.clone());
            slot(toks, i, shape, activity)
        })
        .collect();
    BrainDef {
        key,
        file: file.to_string(),
        key_range,
        memories,
        drop_memories,
        activities,
        slots,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example's brain file, as the corpus writes it.
    const MAGPIE: &str =
        include_str!("../../../examples/scripts/07-creature-hook/magpie.brain.ron");

    fn at(text: &str, r: TextRange) -> &str {
        &text[r.start as usize..r.end as usize]
    }

    /// The host's places, from the engine's `host.json` (`PATINA_MANIFOLD_ENGINE`,
    /// or the checkout linked at `engine/`). With neither the test fails;
    /// `PATINA_SKIP_ENGINE_TESTS=1` skips it.
    fn slots() -> Option<Slots> {
        let engine = std::env::var_os("PATINA_MANIFOLD_ENGINE")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../engine")
            });
        let path = engine.join("crates/manifold-wasm-abi/wit/host.json");
        let Ok(text) = std::fs::read_to_string(&path) else {
            if std::env::var_os("PATINA_SKIP_ENGINE_TESTS").is_some_and(|v| v == "1") {
                return None;
            }
            panic!("no engine at {}", path.display());
        };
        let d = patina_host::HostDescription::parse(&text).expect("host.json");
        Some(Slots::of(&d.brain_hooks.expect("the brain hook tables")))
    }

    fn read(file: &str, text: &str) -> BrainData {
        super::read(file, text, &slots().expect("an engine"))
    }

    #[test]
    fn the_corpus_form_reads_a_brain_and_a_tree() {
        let d = read("magpie.brain.ron", MAGPIE);
        assert_eq!(d.brains.len(), 1);
        assert_eq!(d.trees.len(), 1);
        let b = &d.brains[0];
        assert_eq!(b.key, "game:magpie");
        assert_eq!(at(MAGPIE, b.key_range), "game:magpie");
        assert_eq!(
            b.memories
                .iter()
                .map(|(m, _)| m.as_str())
                .collect::<Vec<_>>(),
            ["game:shiny_drop", "game:friend", "manifold:last_hurt_by"]
        );
        assert_eq!(b.drop_memories, ["game:shiny_drop"]);
        let ids: Vec<_> = b.activities.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["game:steal", "game:follow_friend", "game:flee"]);
        assert_eq!(
            b.activities[0].targets,
            TargetSource::Memory("game:shiny_drop".into())
        );
        assert_eq!(b.activities[0].tree, "game:magpie_steal");
        assert_eq!(b.activities[2].targets, TargetSource::None);
        // One script in the brain: the steal's first consideration.
        assert_eq!(b.slots.len(), 1);
        let s = &b.slots[0];
        assert_eq!(
            (s.name.as_str(), s.shape, s.activity.as_deref()),
            ("shininess", SlotShape::Score, Some("game:steal"))
        );
        assert_eq!(at(MAGPIE, s.range), "shininess");
        assert_eq!(s.line, 17);
        let t = &d.trees[0];
        assert_eq!(t.key, "game:magpie_steal");
        let slots: Vec<_> = t.slots.iter().map(|s| (s.name.as_str(), s.shape)).collect();
        assert_eq!(
            slots,
            [
                ("nest", SlotShape::Target),
                ("hide_treasure", SlotShape::Task)
            ]
        );
    }

    #[test]
    fn the_engine_form_reads_the_same() {
        // One list a file, the impulse inside `Full`, the tree in a file of its
        // own: the same brain, the same slots.
        let brain = r#"// a comment: Script("not_one")
[
    Brain(
        id: "m:magpie",
        senses: [Damage, Items(radius: 16.0, write: "m:shiny_drop", filter: Unreserved)],
        memories: ["m:shiny_drop"],
        awareness: Some("m:creature"),
        presentation_activities: ["idle", "carry"],
        kind: Some(Full(keep_ratio: 0.9,
            impulses: [(on: Event([Memory("m:friend")]), activity: Some("m:follow"), rank: 4)],
            activities: [
                (id: "m:steal", tree: "m:steal", rank: Fixed(2), targets: Memory("m:shiny_drop"),
                 considerations: [(input: Script("shininess"), max: 1.0)]),
            ])),
    ),
]"#;
        let d = read("data/brains/magpie.ron", brain);
        assert_eq!(d.brains.len(), 1);
        let b = &d.brains[0];
        assert_eq!(b.drop_memories, ["m:shiny_drop"]);
        assert_eq!(b.slots.len(), 1, "a comment is not data: {:?}", b.slots);
        assert_eq!(b.slots[0].shape, SlotShape::Score);
        assert_eq!(b.slots[0].activity.as_deref(), Some("m:steal"));
        let tree = r#"[StateTree(id: "m:steal", root: State(name: "hide", tasks: [Script("hide_treasure")]))]"#;
        let d = read("data/state_trees/magpie.ron", tree);
        assert_eq!(d.trees[0].slots[0].shape, SlotShape::Task);
    }

    #[test]
    fn every_place_a_script_stands() {
        let text = r#"
Brain(
    id: "m:b",
    invariants: [Not(Script("i_not")), Script("i_bare")],
    kind: Some(Full(
        impulses: [(on: Event([Script("startled")]), when: Some(Script("w")), activity: Some("m:a"), rank: 4)],
        activities: [
            (id: "m:a", tree: "m:t", rank: Dynamic(cases: [(Script("r"), 3)], default: 1),
             targets: Script("pick"),
             invariants: [All([Script("all_one"), Any([Script("any_one")])])],
             considerations: [(input: Script("score"))]),
        ])),
)
StateTree(
    id: "m:t",
    root: Group(name: "g", enter: Some(Script("g_enter")), children: [
        State(name: "s", enter: Some(Script("s_enter")),
              transitions: [(on: Event([Script("ev")]), guard: Some(Script("guard")), to: Next)],
              tasks: [
                  MoveTo(target: Script("go")),
                  PickUp(item: Script("thing"), reach: 1.0, socket: "mouth"),
                  ClaimSlot(object: Script("obj")),
                  SetMemory(kind: "m:k", value: Script("val")),
                  FollowPath(path: Script("road")),
                  Script("step"),
              ]),
    ]),
)
"#;
        let d = read("all.brain.ron", text);
        let mut got: Vec<(String, SlotShape)> = d
            .brains
            .iter()
            .flat_map(|b| b.slots.iter())
            .chain(d.trees.iter().flat_map(|t| t.slots.iter()))
            .map(|s| (s.name.clone(), s.shape))
            .collect();
        got.sort();
        use SlotShape::*;
        let mut want: Vec<(String, SlotShape)> = [
            ("i_not", Condition),
            ("i_bare", Condition),
            ("startled", Event),
            ("w", Condition),
            ("r", Condition),
            ("pick", Target),
            ("all_one", Condition),
            ("any_one", Condition),
            ("score", Score),
            ("g_enter", Condition),
            ("s_enter", Condition),
            ("ev", Event),
            ("guard", Condition),
            ("go", Target),
            ("thing", Target),
            ("obj", Target),
            ("val", Target),
            ("road", Target),
            ("step", Task),
        ]
        .into_iter()
        .map(|(n, s)| (n.to_string(), s))
        .collect();
        want.sort();
        assert_eq!(got, want);
        // The activity's own: its rank's case, its targets, invariants and score.
        let b = &d.brains[0];
        let of = |n: &str| {
            b.slots
                .iter()
                .find(|s| s.name == n)
                .unwrap()
                .activity
                .clone()
        };
        assert_eq!(of("pick").as_deref(), Some("m:a"));
        assert_eq!(of("score").as_deref(), Some("m:a"));
        assert_eq!(of("startled"), None);
        assert_eq!(b.activities[0].targets, TargetSource::Script("pick".into()));
    }

    #[test]
    fn memory_kinds() {
        let text = r#"[
    MemoryKind(id: "m:shiny_drop", value: Entity, ttl: Some(2.0)),
    MemoryKind(id: "m:friend", value: Entity, persist: true),
    MemoryKind(id: "m:seen", value: EntityList(3)),
    MemoryKind(id: "m:odd", value: Shape),
]"#;
        let d = read("data/memories/m.ron", text);
        let kinds: Vec<_> = d
            .memory_kinds
            .iter()
            .map(|k| (k.key.as_str(), k.value.clone(), k.persist))
            .collect();
        assert_eq!(
            kinds,
            [
                ("m:shiny_drop", MemoryType::Entity, false),
                ("m:friend", MemoryType::Entity, true),
                ("m:seen", MemoryType::EntityList(3), false),
                ("m:odd", MemoryType::Unknown("Shape".into()), false),
            ]
        );
        assert!(is_brain_file("data/memories/m.ron"));
        assert!(!is_brain_file("data/items/m.ron"));
    }
}
