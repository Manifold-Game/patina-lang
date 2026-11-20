//! A creature for the interpreter's world [H1 to H7]: what the engine keeps for the
//! entity a run is about, answering the prelude's creature members by their
//! bindings' names (`Brain.recall`, `Carrier.take`, `Container.put`): its brain's
//! memories, what it carries, the container a setting points at, the drops it can
//! see, where it looks and what it plays. A test sets it up, hands it to the
//! world's host ([`Creature::install`]) and reads what changed.
//!
//! Values are the compiled code's flat ones: an entity is its handle and lasting
//! id, an asset its key's text in memory, a stack the engine's held value, its
//! kind's key and how many [A6].

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::world::World;
use crate::{Memory, Val};

/// Where the creature writes the text it hands the code (an item's key): far past
/// what a test's runs allocate.
const TEXT: u32 = 4 << 20;

/// An item lying in the world: a drop the creature can see, carry or take.
#[derive(Clone, Debug, PartialEq)]
pub struct Drop {
    pub handle: i64,
    pub id: i64,
    pub kind: String,
    pub count: i64,
    /// What it came from: an entity's handle and lasting id.
    pub dropped_by: Option<(i64, i64)>,
}

/// Items in a place, by kind: `(kind, count)`.
pub type Items = Vec<(String, i64)>;

#[derive(Clone, Debug, Default)]
pub struct Creature {
    /// What its brain remembers, by the memory kind's key: an entity's handle and
    /// lasting id.
    pub memories: BTreeMap<String, (i64, i64)>,
    /// What it remembers of any other value, by kind: the code's flat values (a
    /// tick as how long ago, a list where its rows are and how many).
    pub values: BTreeMap<String, Vec<Val>>,
    /// The drop in its mouth.
    pub carry: Option<Drop>,
    /// The drops it can see.
    pub drops: Vec<Drop>,
    /// The container its setting points at, and how many stacks it has room for.
    pub nest: Items,
    pub nest_room: usize,
    /// Where the nest is.
    pub nest_at: [f64; 3],
    /// What was let go of or didn't fit, at its feet or the nest's.
    pub ground: Items,
    /// Stacks a run holds, by their held value (from 1).
    pub held: Vec<Option<(String, i64)>>,
    /// Where it was turned to look, and the plays it played, in order.
    pub looks: Vec<[f64; 3]>,
    pub plays: Vec<String>,
    /// The activity its brain runs, by key, and that activity's target: an
    /// entity's handle and lasting id.
    pub activity: Option<String>,
    pub target: Option<(i64, i64)>,
    /// Whether code pinned it awake [H7].
    pub keep_awake: bool,
    text_at: u32,
    /// What it was when each open nested run began: a run that fails puts it back
    /// [A2].
    runs: Vec<Creature>,
}

fn text(mem: &Memory, ptr: Val, len: Val) -> String {
    let bytes = mem
        .read(ptr.i32() as u32, len.i32() as u32)
        .expect("a key in memory");
    String::from_utf8_lossy(bytes).into_owned()
}

impl Creature {
    /// Hand the creature to `world`'s host: it answers the creature's members,
    /// and anything else is left to the host's default.
    pub fn install(world: &mut World<'_>) -> Rc<RefCell<Creature>> {
        let c = Rc::new(RefCell::new(Creature::default()));
        let mine = Rc::clone(&c);
        world.m.host.hook = Some(Box::new(move |name, args, mem| {
            mine.borrow_mut().answer(name, args, mem)
        }));
        c
    }

    /// Text in memory the code can read: `(ptr, len)`.
    fn put_text(&mut self, mem: &mut Memory, s: &str) -> [Val; 2] {
        let at = TEXT + self.text_at;
        let end = (at as usize) + s.len();
        if mem.bytes.len() < end {
            mem.bytes.resize(end.next_multiple_of(65536), 0);
        }
        mem.write(at, s.as_bytes()).expect("room for text");
        self.text_at += s.len() as u32;
        [Val::I32(at as i32), Val::I32(s.len() as i32)]
    }

    fn drop_of(&self, handle: i64) -> Option<&Drop> {
        self.drops
            .iter()
            .chain(self.carry.as_ref())
            .find(|d| d.handle == handle)
    }

    /// A stack the code hands back: what it is.
    fn stack(&self, mem: &Memory, v: &[Val]) -> (String, i64) {
        let held = v[0].i32();
        match self.held.get(held as usize - 1).cloned().flatten() {
            Some(s) => s,
            None => (text(mem, v[1], v[2]), v[3].i64()),
        }
    }

    fn let_go(&mut self, held: i32) {
        if let Some(slot) = self.held.get_mut(held as usize - 1) {
            *slot = None;
        }
    }

    fn answer(&mut self, name: &str, args: &[Val], mem: &mut Memory) -> Option<Vec<Val>> {
        // An `Entity?` (or an `ItemDrop?`): whether it is there, then its handle and
        // lasting id.
        let maybe = |e: Option<(i64, i64)>| match e {
            Some((h, id)) => vec![Val::I32(1), Val::I64(h), Val::I64(id)],
            None => vec![Val::I32(0), Val::I64(0), Val::I64(0)],
        };
        Some(match name {
            "run_begin" => {
                let mut was = self.clone();
                was.runs.clear();
                self.runs.push(was);
                vec![]
            }
            "run_end" => {
                let was = self.runs.pop().expect("a nested run to end");
                if args[0].i32() == 0 {
                    let runs = std::mem::take(&mut self.runs);
                    let text_at = self.text_at;
                    *self = was;
                    self.runs = runs;
                    self.text_at = text_at;
                }
                vec![]
            }
            // The creature's brain and carry are the entity that has them.
            "Entity.Brain" | "Entity.Carrier" => args[..2].to_vec(),
            "Brain.recall" => {
                let kind = text(mem, args[2], args[3]);
                match self.values.get(&kind) {
                    Some(v) => [vec![Val::I32(1)], v.clone()].concat(),
                    None => maybe(self.memories.get(&kind).copied()),
                }
            }
            "Brain.remember" => {
                let kind = text(mem, args[2], args[3]);
                let vals = &args[4..args.len() - 2];
                match vals {
                    [Val::I64(h), Val::I64(id)] => {
                        self.memories.insert(kind, (*h, *id));
                    }
                    _ => {
                        self.values.insert(kind, vals.to_vec());
                    }
                }
                vec![]
            }
            "Brain.forget" => {
                let kind = text(mem, args[2], args[3]);
                self.memories.remove(&kind);
                self.values.remove(&kind);
                vec![]
            }
            "Brain.activity" => match self.activity.clone() {
                Some(a) => {
                    let [p, n] = self.put_text(mem, &a);
                    vec![Val::I32(1), p, n]
                }
                None => vec![Val::I32(0), Val::I32(0), Val::I32(0)],
            },
            "Brain.target" => maybe(self.target),
            "Brain.keep_awake" => {
                self.keep_awake = args[2].i32() != 0;
                vec![]
            }
            "Carrier.held" => maybe(self.carry.as_ref().map(|d| (d.handle, d.id))),
            "Carrier.take" => {
                let d = self.carry.take().expect("`take` with nothing carried");
                self.held.push(Some((d.kind.clone(), d.count)));
                let held = self.held.len() as i32;
                let [p, n] = self.put_text(mem, &d.kind);
                vec![Val::I32(held), p, n, Val::I64(d.count)]
            }
            "Carrier.drop_here" => {
                if let Some(d) = self.carry.take() {
                    self.ground.push((d.kind, d.count));
                }
                vec![]
            }
            "ItemDrop.kind" => {
                let kind = self.drop_of(args[0].i64())?.kind.clone();
                self.put_text(mem, &kind).to_vec()
            }
            "ItemDrop.count" => vec![Val::I64(self.drop_of(args[0].i64())?.count)],
            "ItemDrop.dropped_by" => maybe(self.drop_of(args[0].i64())?.dropped_by),
            "Container.position" => self.nest_at.iter().map(|x| Val::F64(*x)).collect(),
            // Fails `.full` (case 0) when there is no room; the stack is still
            // the run's.
            "Container.put" => {
                if self.nest.len() >= self.nest_room {
                    return Some(vec![Val::I32(0)]);
                }
                let s = self.stack(mem, &args[1..5]);
                self.let_go(args[1].i32());
                self.nest.push(s);
                vec![Val::I32(-1)]
            }
            "Container.put_or_drop" => {
                let s = self.stack(mem, &args[1..5]);
                self.let_go(args[1].i32());
                if self.nest.len() < self.nest_room {
                    self.nest.push(s);
                } else {
                    self.ground.push(s);
                }
                vec![]
            }
            "Entity.look_at" => {
                self.looks
                    .push([args[2].f64(), args[3].f64(), args[4].f64()]);
                vec![]
            }
            "Entity.play_animation" => {
                let play = text(mem, args[2], args[3]);
                self.plays.push(play);
                vec![]
            }
            _ => return None,
        })
    }
}
