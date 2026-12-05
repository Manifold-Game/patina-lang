//! A scripted host for a linked module: every import the module makes is answered
//! here and written down, so a test sees what the generated glue asks of the engine
//! and can answer as the engine would, or refuse.
//!
//! An import is named as the contract names it, without the version:
//! `manifold:entity/entity#ref-of`. What every run needs is built in, as the engine
//! behaves:
//!
//! - the call's bundle (`manifold:ecs/resource-bundle`): reads answer from
//!   [`Scripted::parts`], which holds what the entities carry and, over it, what the
//!   run has staged (a run reads its own writes, as `BundleState` does);
//! - the journal (`manifold:core/journal`): a nested run's staged writes are undone
//!   by `rollback`;
//! - `manifold:entity/predicted#server-begin` and `#server-end`: a block runs when
//!   [`Scripted::server`] is set, and [`Scripted::depth`] counts the blocks open;
//!   with [`Scripted::presser`] set, a predicted run outside a block reads only
//!   that body's parts, and any other entity's are absent, as the engine stages a
//!   predicted call's bundle (inside a block the server's reads reach the world);
//! - `manifold:core/diagnostics`: `failing` keeps its reason;
//! - `manifold:world/world-time#tick-rate`;
//! - `manifold:world/world-spaces#space-of`: `none`, every entity in the default world.
//!
//! Anything else must be given an answer with [`Scripted::on`]; an import with none
//! ends the run with [`Trap::Host`], so a test never passes over a call it did not
//! expect. Results that travel in memory (a `result`, an `option`, a list) are
//! written by the answer through [`Cx`], whose `alloc` hands out memory the guest
//! never uses.

use std::collections::BTreeMap;

use patina_ir::{Callee, ValTy};

use crate::{Host, Memory, Reply, Trap, Val};

/// One import the module made.
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    /// `manifold:entity/entity#ref-of`.
    pub name: String,
    pub args: Vec<Val>,
    /// How many `server { }` blocks were open.
    pub depth: u32,
    /// Whether a predicted run was in progress on a machine that skips blocks or
    /// runs them: the test says so with [`Scripted::predicted`].
    pub predicted: bool,
}

/// A staged change of the bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Write {
    pub entity: u64,
    pub type_id: u64,
    pub bytes: Vec<u8>,
    /// `insert-entity-component`, not `write-entity-component`.
    pub insert: bool,
}

/// What an answer may touch.
pub struct Cx<'a> {
    pub mem: &'a mut Memory,
    arena: &'a mut u32,
}

impl Cx<'_> {
    /// Memory for something the host hands the guest (a list's bytes).
    pub fn alloc(&mut self, bytes: &[u8]) -> u32 {
        let at = (*self.arena + 7) & !7;
        *self.arena = at + bytes.len() as u32;
        self.mem.ensure(*self.arena + 8);
        self.mem.write(at, bytes).expect("the arena is mapped");
        at
    }

    /// The text at `(ptr, len)`.
    pub fn text(&self, ptr: Val, len: Val) -> String {
        String::from_utf8_lossy(
            self.mem
                .read(ptr.i32() as u32, len.i32() as u32)
                .unwrap_or(&[]),
        )
        .into_owned()
    }

    /// The bytes at `(ptr, len)`.
    pub fn bytes(&self, ptr: Val, len: Val) -> Vec<u8> {
        self.mem
            .read(ptr.i32() as u32, len.i32() as u32)
            .unwrap_or(&[])
            .to_vec()
    }

    pub fn u8(&mut self, at: u32, v: u8) {
        self.mem.ensure(at + 8);
        self.mem.write(at, &[v]).expect("mapped");
    }

    pub fn u32(&mut self, at: u32, v: u32) {
        self.mem.ensure(at + 8);
        self.mem.write(at, &v.to_le_bytes()).expect("mapped");
    }

    pub fn u64(&mut self, at: u32, v: u64) {
        self.mem.ensure(at + 16);
        self.mem.write(at, &v.to_le_bytes()).expect("mapped");
    }

    /// `option<list<u8>>` or `result<list<u8>, _>` at a return area: the tag at
    /// `rp`, the list at `rp + payload`.
    pub fn list_at(&mut self, rp: u32, tag: u8, payload: u32, bytes: &[u8]) {
        self.u8(rp, tag);
        let at = self.alloc(bytes);
        self.u32(rp + payload, at);
        self.u32(rp + payload + 4, bytes.len() as u32);
    }
}

/// What entities carry: each part's bytes by (entity, type id).
pub type Parts = BTreeMap<(u64, u64), Vec<u8>>;

type Answer = Box<dyn FnMut(&mut Cx<'_>, &[Val]) -> Result<Vec<Val>, Trap>>;

/// Where the host's own memory starts: far above anything a test's guest heap
/// reaches.
const ARENA: u32 = 4 << 20;

pub struct Scripted {
    /// Every import made, in order.
    pub log: Vec<Asked>,
    /// The server's run: `server-begin` answers true.
    pub server: bool,
    /// A predicted run is in progress.
    pub predicted: bool,
    /// The body a predicted run is for: outside `server { }` its bundle holds only
    /// this entity's parts.
    pub presser: Option<u64>,
    /// The `server { }` blocks open.
    pub depth: u32,
    /// Part types a predicted run is handed only inside `server { }`: the parts
    /// the presser is not sent, for a host that does not stage them outside a
    /// block. Outside one such a part reads as absent, on the server too.
    pub unsent: std::collections::BTreeSet<u64>,
    /// What each entity carries, by (entity, type id), with the run's staged
    /// writes over it.
    pub parts: Parts,
    /// Every staged write and insert still standing, in order.
    pub writes: Vec<Write>,
    /// The reasons given to `diagnostics#failing`.
    pub failing: Vec<String>,
    /// The journal: what `parts` and `writes` were when each open run began.
    runs: Vec<(Parts, usize)>,
    /// `begin`, `commit` and `rollback`, in order.
    pub journal: Vec<&'static str>,
    pub tick_rate: i32,
    answers: BTreeMap<String, Answer>,
    arena: u32,
}

impl Default for Scripted {
    fn default() -> Self {
        Scripted {
            log: Vec::new(),
            server: true,
            predicted: false,
            presser: None,
            depth: 0,
            unsent: Default::default(),
            parts: BTreeMap::new(),
            writes: Vec::new(),
            failing: Vec::new(),
            runs: Vec::new(),
            journal: Vec::new(),
            tick_rate: 40,
            answers: BTreeMap::new(),
            arena: ARENA,
        }
    }
}

/// `manifold:entity/entity@0.2.0` and `asset-key` as `manifold:entity/entity#asset-key`.
pub fn import_name(module: &str, name: &str) -> String {
    let iface = module.split('@').next().unwrap_or(module);
    format!("{iface}#{name}")
}

const BUNDLE: &str = "manifold:ecs/resource-bundle#[method]resource-bundle-handle.";

impl Scripted {
    pub fn new() -> Self {
        Self::default()
    }

    /// Answer import `name` with `f`.
    pub fn on(
        &mut self,
        name: &str,
        f: impl FnMut(&mut Cx<'_>, &[Val]) -> Result<Vec<Val>, Trap> + 'static,
    ) -> &mut Self {
        self.answers.insert(name.to_string(), Box::new(f));
        self
    }

    /// Every call made to import `name`.
    pub fn asked(&self, name: &str) -> Vec<&Asked> {
        self.log.iter().filter(|a| a.name == name).collect()
    }

    /// The staged writes and inserts of type `type_id` on `entity`.
    pub fn written(&self, entity: u64, type_id: u64) -> Vec<&Write> {
        self.writes
            .iter()
            .filter(|w| w.entity == entity && w.type_id == type_id)
            .collect()
    }

    fn built_in(&mut self, cx: &mut Cx<'_>, name: &str, args: &[Val]) -> Option<Vec<Val>> {
        if let Some(method) = name.strip_prefix(BUNDLE) {
            let key = |a: &[Val]| (a[1].i64() as u64, a[2].i64() as u64);
            return Some(match method {
                "read-entity-component" => {
                    let rp = args[3].i32() as u32;
                    let staged = match self.presser {
                        Some(body) if self.predicted && self.depth == 0 => key(args).0 == body,
                        _ => true,
                    };
                    let staged = staged
                        && !(self.predicted
                            && self.depth == 0
                            && self.unsent.contains(&key(args).1));
                    match self.parts.get(&key(args)).filter(|_| staged) {
                        Some(bytes) => cx.list_at(rp, 1, 4, &bytes.clone()),
                        None => cx.u8(rp, 0),
                    }
                    vec![]
                }
                // `read-entity-component` for each entity of a list (lists-seams S7):
                // their bytes end to end, and each one's length, `u32::MAX` for an
                // entity without the component. Read as the single read is.
                "read-entity-components" => {
                    let type_id = args[1].i64() as u64;
                    let ents = cx.bytes(args[2], Val::I32(args[3].i32() * 8));
                    let rp = args[4].i32() as u32;
                    let (mut data, mut sizes) = (Vec::new(), Vec::new());
                    for e in ents.chunks(8) {
                        let entity = u64::from_le_bytes(e.try_into().unwrap());
                        let staged = match self.presser {
                            Some(body) if self.predicted && self.depth == 0 => entity == body,
                            _ => true,
                        } && !(self.predicted
                            && self.depth == 0
                            && self.unsent.contains(&type_id));
                        match self.parts.get(&(entity, type_id)).filter(|_| staged) {
                            Some(bytes) => {
                                sizes.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
                                data.extend_from_slice(bytes);
                            }
                            None => sizes.extend_from_slice(&u32::MAX.to_le_bytes()),
                        }
                    }
                    let (d, z) = (cx.alloc(&data), cx.alloc(&sizes));
                    cx.u32(rp, d);
                    cx.u32(rp + 4, data.len() as u32);
                    cx.u32(rp + 8, z);
                    cx.u32(rp + 12, (sizes.len() / 4) as u32);
                    vec![]
                }
                "write-entity-component" | "insert-entity-component" => {
                    let bytes = cx.bytes(args[3], args[4]);
                    let (entity, type_id) = key(args);
                    self.parts.insert((entity, type_id), bytes.clone());
                    self.writes.push(Write {
                        entity,
                        type_id,
                        bytes,
                        insert: method == "insert-entity-component",
                    });
                    vec![]
                }
                _ => return None,
            });
        }
        Some(match name {
            "manifold:ecs/resource-bundle#[resource-drop]resource-bundle-handle" => vec![],
            "manifold:entity/predicted#server-begin" => {
                if self.server {
                    self.depth += 1;
                }
                vec![Val::I32(i32::from(self.server))]
            }
            "manifold:entity/predicted#server-end" => {
                self.depth = self.depth.saturating_sub(1);
                vec![]
            }
            "manifold:core/journal#begin" => {
                self.runs.push((self.parts.clone(), self.writes.len()));
                self.journal.push("begin");
                vec![Val::I32(self.runs.len() as i32)]
            }
            "manifold:core/journal#commit" => {
                self.journal.push("commit");
                vec![Val::I32(i32::from(self.runs.pop().is_some()))]
            }
            "manifold:core/journal#rollback" => {
                self.journal.push("rollback");
                match self.runs.pop() {
                    Some((parts, writes)) => {
                        self.parts = parts;
                        self.writes.truncate(writes);
                        vec![Val::I32(1)]
                    }
                    None => vec![Val::I32(0)],
                }
            }
            "manifold:core/diagnostics#failing" => {
                self.failing.push(cx.text(args[0], args[1]));
                vec![]
            }
            "manifold:core/diagnostics#enter" | "manifold:core/diagnostics#leave" => vec![],
            "manifold:world/world-time#tick-rate" => vec![Val::I32(self.tick_rate)],
            // No other mod's call is being answered: no player carried into it; and
            // a carry to the next call is taken (a test that calls across mods
            // answers itself) [Q34].
            "manifold:interop/calls#run-player" => {
                cx.u8(args[0].i32() as u32, 0);
                vec![]
            }
            "manifold:interop/calls#carry-player" => vec![],
            // No player's body: a run that looks for the player who caused it finds
            // none (a test with players answers itself) [B6].
            "manifold:entity/entity#player-of" => {
                let rp = args[args.len() - 1].i32() as u32;
                for k in 0..4 {
                    cx.u64(rp + 8 * k, 0);
                }
                vec![]
            }
            // The world an entity is in: none named, so the code's `world` is the
            // default world, as before O8 (a test that moves things answers itself).
            "manifold:world/world-spaces#space-of" => {
                cx.u8(args[args.len() - 1].i32() as u32, 0);
                vec![]
            }
            _ => return None,
        })
    }
}

impl Host for Scripted {
    fn call(
        &mut self,
        mem: &mut Memory,
        callee: &Callee,
        args: &[Val],
        _results: &[ValTy],
    ) -> Result<Reply, Trap> {
        let Callee::Import { module, name } = callee else {
            return Err(Trap::Host(format!(
                "a linked module holds what it calls, but not {callee:?}"
            )));
        };
        let name = import_name(module, name);
        self.log.push(Asked {
            name: name.clone(),
            args: args.to_vec(),
            depth: self.depth,
            predicted: self.predicted,
        });
        let mut arena = self.arena;
        let mut cx = Cx {
            mem,
            arena: &mut arena,
        };
        // A test's answer comes before the built-in one.
        let out = match self.answers.get_mut(&name) {
            Some(f) => Some(f(&mut cx, args)?),
            None => self.built_in(&mut cx, &name, args),
        };
        self.arena = arena;
        match out {
            Some(v) => Ok(Reply::Values(v)),
            None => Err(Trap::Host(format!("the test gave no answer for `{name}`"))),
        }
    }
}
