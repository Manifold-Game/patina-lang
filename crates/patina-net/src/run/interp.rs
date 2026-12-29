//! The interpreter tier on the net host: each mod's code, lowered by the front end
//! as the generic backend lowers it, one world for each mod on each node
//! ([`InterpMods::on_carriers`]). The net host's members are answered as its
//! [`Profile`] says, and finding nodes ([`find`]) from the plan's nodes. A release
//! takes the first mod's worlds up at its next version ([`InterpMods::release`]).

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use patina_interp::world::alloc;
use patina_interp::{Memory, Trap, Val};
use patina_toy::run::Tier;
use patina_toy::run::interp::mods::{FindHook, InterpMods, ModCode, Release, compile_mod_for};
use patina_toy::run::interp::{Member, Profile, Refused};

use super::build::Program;
use super::{NodeTier, Stop, entry_of};
use crate::NetHost;

/// The net host's members on this tier: `Log.line` writes a line, `Clock.now`
/// gives the beat.
pub fn profile() -> Profile {
    let members = [("Log.line", Member::Line), ("Clock.now", Member::Now)];
    Profile {
        members: members.map(|(n, m)| (n.to_string(), m)).into(),
        rate: NetHost.rate(),
    }
}

/// Each version of each mod of `program`, lowered: by mod, then by version.
pub fn compile_program(program: &Program) -> Result<Vec<Vec<ModCode>>, String> {
    (program.mods.iter())
        .map(|m| m.versions.iter().map(|v| compile(&v.analysis)).collect())
        .collect()
}

/// The mod `analysis` checked, lowered for a host of instances.
pub fn compile(analysis: &patina_db::Analysis) -> Result<ModCode, String> {
    compile_mod_for(analysis, true).map_err(|r| match r {
        Refused::Mistakes(d) => format!("the front end refuses the mod: {d:?}"),
        Refused::Broken(e) => format!("the interpreter tier: {e}"),
    })
}

/// Each node's handle and the parts it carries, by identity (`bells::Bell`), in the
/// order made: shared with the find hook, which a node taken away leaves.
pub type Named = Rc<RefCell<Vec<(u64, BTreeSet<String>)>>>;

/// `world.all(Unit)` answered from `nodes`: every node that carries the unit, named
/// by its identity as the link names it to the host, in the order they were made, a
/// row of [`patina_ir::ENTITY_BYTES`] each (its handle, its lasting id, which is its
/// handle, and no generation).
pub fn find(nodes: Named) -> FindHook {
    Box::new(
        move |name: &str, _args: &[Val], mem: &mut Memory, heap: &mut u32| {
            let unit = name.strip_prefix("patina.query.unit.")?;
            let handles: Vec<u64> = (nodes.borrow().iter())
                .filter(|(_, carried)| carried.contains(unit))
                .map(|(h, _)| *h)
                .collect();
            let row = patina_ir::ENTITY_BYTES;
            let rows = alloc(heap, mem, row * handles.len() as u32 + 8, 8);
            for (i, h) in handles.iter().enumerate() {
                let mut bytes = Vec::new();
                bytes.extend(h.to_le_bytes());
                bytes.extend(h.to_le_bytes());
                bytes.extend(0u64.to_le_bytes());
                if let Err(t) = mem.write(rows + row * i as u32, &bytes) {
                    return Some(Err::<Vec<Val>, Trap>(t));
                }
            }
            Some(Ok(vec![
                Val::I32(rows as i32),
                Val::I32(handles.len() as i32),
            ]))
        },
    )
}

/// The mods on the interpreter, a world for each mod on each node.
pub struct NetInterp<'c> {
    mods: InterpMods<'c>,
    /// Each node's handle and the parts it carries, by name: what finding answers.
    named: Named,
    program: &'c Program,
    /// Each mod's versions, lowered ([`compile_program`]).
    codes: &'c [Vec<ModCode>],
    /// The first mod's version running, and the one the next release takes up.
    running: usize,
    next: usize,
}

impl<'c> NetInterp<'c> {
    /// `program`'s mods at their first versions (`codes`, [`compile_program`]), on
    /// the program's nodes.
    pub fn new(program: &'c Program, codes: &'c [Vec<ModCode>]) -> Result<Self, String> {
        let nodes = program.nodes()?;
        let first: Vec<&ModCode> = codes.iter().map(|vs| &vs[0]).collect();
        let index = |m: usize, name: &str| {
            (first[m].compiled.units.iter())
                .position(|u| u.name == name)
                .ok_or_else(|| format!("no part `{name}` in mod `{}`", first[m].id))
        };
        let mut placed = Vec::new();
        for (h, carried) in &nodes {
            let parts = (carried.iter())
                .map(|(m, name)| Ok((*m, index(*m, name)?)))
                .collect::<Result<BTreeSet<_>, String>>()?;
            placed.push((*h, parts));
        }
        let named = Rc::new(RefCell::new(program.node_identities()?));
        let router = program.router(0)?;
        let mut mods =
            InterpMods::on_carriers(&first, router, &placed, &profile(), find(named.clone()))?;
        // The net host sends a node's gone notice (`guest.instances.gone`).
        mods.send_gone_notices();
        Ok(NetInterp {
            mods,
            named,
            program,
            codes,
            running: 0,
            next: 1,
        })
    }

    /// The world of mod `m` on node `node`.
    fn world(&self, m: usize, node: u64) -> Result<usize, Stop> {
        self.mods
            .world_on(m, node)
            .ok_or_else(|| Stop::Broken(format!("no node {node}")))
    }
}

impl NodeTier for NetInterp<'_> {
    fn set_now(&mut self, beat: i64) {
        self.mods.set_now(beat);
    }

    fn run(&mut self, node: u64, entry: &str) -> Result<i64, Stop> {
        let ids: Vec<&str> = self.program.mods.iter().map(|m| m.id.as_str()).collect();
        let (m, body) = entry_of(&ids, entry).map_err(Stop::Broken)?;
        let w = self.world(m, node)?;
        self.mods.run_in(w, body)
    }

    fn resume(&mut self, node: u64, now: i64) -> Result<(), Stop> {
        for m in 0..self.mods.mods() {
            let w = self.world(m, node)?;
            if (0..=now).contains(&self.mods.wake_in(w)) {
                self.mods.resume_in(w, now)?;
            }
        }
        Ok(())
    }

    fn wake(&self, node: u64) -> i64 {
        (0..self.mods.mods())
            .filter_map(|m| self.world(m, node).ok())
            .map(|w| self.mods.wake_in(w))
            .filter(|w| *w >= 0)
            .min()
            .unwrap_or(-1)
    }

    fn reload(&mut self) -> Result<(), String> {
        // The worlds hold their state as values: a reload leaves it as it was.
        Ok(())
    }

    fn release(&mut self) -> Result<(), (u64, Stop)> {
        let (running, next) = (self.running, self.next);
        let Some(code) = self.codes[0].get(next) else {
            return Err((0, Stop::Broken("a release with no next version".into())));
        };
        self.next += 1;
        let broken = |e: String| (0, Stop::Broken(e));
        let was = self.program.unit_versions(running).map_err(broken)?;
        let now = self.program.unit_versions(next).map_err(broken)?;
        let release = Release {
            next: code,
            router: self.program.router(next).map_err(broken)?,
            was: &was,
            now: &now,
        };
        self.mods.release(0, release, &profile())?;
        self.running = next;
        Ok(())
    }

    fn gone(&mut self, node: u64) -> Result<(), Stop> {
        self.named.borrow_mut().retain(|(n, _)| *n != node);
        self.mods.gone(node)
    }

    fn take_lines(&mut self) -> Vec<String> {
        self.mods.take_lines()
    }

    fn take_fault(&mut self) -> Option<String> {
        self.mods.take_fault()
    }

    fn take_faulted(&mut self) -> Vec<String> {
        self.mods.take_faulted()
    }
}
