//! The interpreter tier on the net host: the mod's code, lowered by the front end
//! as the generic backend lowers it, one world for each node
//! ([`InterpMods::on_carriers`]). The net host's members are answered as its
//! [`Profile`] says, and finding nodes ([`find`]) from the plan's nodes.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use patina_interp::world::alloc;
use patina_interp::{Memory, Trap, Val};
use patina_toy::run::Tier;
use patina_toy::run::interp::mods::{FindHook, InterpMods, ModCode, compile_mod_for};
use patina_toy::run::interp::{Member, Profile, Refused};

use super::{NodeTier, Stop};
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

/// The mod `analysis` checked, lowered for a host of instances.
pub fn compile(analysis: &patina_db::Analysis) -> Result<ModCode, String> {
    compile_mod_for(analysis, true).map_err(|r| match r {
        Refused::Mistakes(d) => format!("the front end refuses the mod: {d:?}"),
        Refused::Broken(e) => format!("the interpreter tier: {e}"),
    })
}

/// Each node's handle and the parts it carries, by name, in the order made: shared
/// with the find hook, which a node taken away leaves.
pub type Nodes = Rc<RefCell<Vec<(u64, BTreeSet<String>)>>>;

/// `world.all(Unit)` answered from `nodes`: every node that carries the unit, in
/// the order they were made, a row of [`patina_ir::ENTITY_BYTES`] each (its handle,
/// its lasting id, which is its handle, and no generation).
pub fn find(nodes: Nodes) -> FindHook {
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

/// The mod on the interpreter, a world for each node.
pub struct NetInterp<'c> {
    mods: InterpMods<'c>,
    /// Each node's handle and the parts it carries, by name: what finding answers.
    named: Nodes,
}

impl<'c> NetInterp<'c> {
    /// `code` on `nodes` (each node's handle and the indexes of the parts it
    /// carries).
    pub fn new(code: &'c ModCode, nodes: &[(u64, BTreeSet<usize>)]) -> Result<Self, String> {
        let units = &code.compiled.units;
        let named = (nodes.iter())
            .map(|(h, cs)| (*h, cs.iter().map(|ci| units[*ci].name.clone()).collect()))
            .collect();
        let named = Rc::new(RefCell::new(named));
        let mut mods = InterpMods::on_carriers(code, nodes, &profile(), find(named.clone()))?;
        // The net host sends a node's gone notice (`guest.instances.gone`).
        mods.send_gone_notices();
        Ok(NetInterp { mods, named })
    }

    /// The world of node `node`.
    fn world(&self, node: u64) -> Result<usize, Stop> {
        self.mods
            .world_on(node)
            .ok_or_else(|| Stop::Broken(format!("no node {node}")))
    }
}

impl NodeTier for NetInterp<'_> {
    fn set_now(&mut self, beat: i64) {
        self.mods.set_now(beat);
    }

    fn run(&mut self, node: u64, entry: &str) -> Result<i64, Stop> {
        let w = self.world(node)?;
        self.mods.run_in(w, entry)
    }

    fn resume(&mut self, node: u64, now: i64) -> Result<(), Stop> {
        let w = self.world(node)?;
        self.mods.resume_in(w, now)
    }

    fn wake(&self, node: u64) -> i64 {
        self.world(node).map_or(-1, |w| self.mods.wake_in(w))
    }

    fn reload(&mut self) -> Result<(), String> {
        // The worlds hold their state as values: a reload leaves it as it was.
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
}
