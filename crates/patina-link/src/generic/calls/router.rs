//! The host's side of calls between mods: which mod serves what, checked when each
//! is loaded, and which are running.

use std::collections::BTreeMap;

use super::CallTable;

/// What a host keeps to route calls between the mods it runs: each mod's
/// [`CallTable`], in the order they were loaded, and the mods running now, outermost
/// first. A host:
///
/// 1. registers each mod, dependencies first, with its table and the dependencies
///    its manifest declares ([`Router::register`]), which refuses a mod that can't
///    run with the others;
/// 2. around each run it starts, [`Router::enter`]s the mod and [`Router::leave`]s
///    it after;
/// 3. answers the module's `guest.mods.call` by [`Router::route`] then
///    [`Router::enter`] (which refuses re-entry) and the target's `serve`, then
///    [`Router::leave`]; `guest.mods.loaded` by [`Router::loaded`]; and
///    `guest.mods.things` by [`Router::offers`];
/// 4. keeps what a run tells through `guest.mods.raise` until the run that started
///    it all returns, then hands each event to the `hear` export of every mod
///    [`Router::hearers`] names, each a run of its own, in turn.
#[derive(Clone, Debug, Default)]
pub struct Router {
    mods: Vec<(String, CallTable)>,
    running: Vec<usize>,
}

impl Router {
    /// A router with no mod.
    pub fn new() -> Router {
        Router::default()
    }

    /// Load mod `id` with the table `table` its build gave, `deps` the mods its
    /// manifest declares, each with whether it is optional: its index, or why it
    /// can't run with the mods loaded before it. Refused: a call into a mod it
    /// doesn't declare, into a required dependency that isn't loaded, or of a
    /// function its dependency doesn't serve with the signature it was built
    /// against. A call into an optional dependency that isn't loaded is the code's
    /// to guard with `if mod`.
    pub fn register(
        &mut self,
        id: &str,
        deps: &BTreeMap<String, bool>,
        table: CallTable,
    ) -> Result<usize, String> {
        if self.index(id).is_some() {
            return Err(format!("`{id}` is loaded already"));
        }
        for call in &table.calls {
            let Some(optional) = deps.get(&call.module) else {
                return Err(format!(
                    "`{id}` calls `{}`, and its manifest doesn't declare `{}`",
                    call.name, call.module
                ));
            };
            let Some(target) = self.index(&call.module) else {
                if *optional {
                    continue;
                }
                return Err(format!(
                    "`{id}` needs `{}`, which isn't loaded",
                    call.module
                ));
            };
            let served = self.mods[target]
                .1
                .serves
                .iter()
                .find(|s| s.unit == call.unit && s.function == call.function);
            match served {
                None => {
                    return Err(format!(
                        "`{id}` calls `{}`, which `{}` doesn't offer",
                        call.name, call.module
                    ));
                }
                Some(s) if s.signature != call.signature => {
                    return Err(format!(
                        "`{id}` was built against another `{}` than `{}` offers: build it again",
                        call.name, call.module
                    ));
                }
                Some(_) => {}
            }
        }
        self.check_hears(id, deps, &table)?;
        self.mods.push((id.to_string(), table));
        Ok(self.mods.len() - 1)
    }

    /// That each event mod `id` hears (its `table`'s `hear` lines) is of a mod its
    /// manifest declares and, when that mod is loaded, one it raises with the values
    /// `id` was built against.
    fn check_hears(
        &self,
        id: &str,
        deps: &BTreeMap<String, bool>,
        table: &CallTable,
    ) -> Result<(), String> {
        for hear in &table.hears {
            if !deps.contains_key(&hear.module) {
                return Err(format!(
                    "`{id}` hears `{}`, and its manifest doesn't declare `{}`",
                    hear.name, hear.module
                ));
            }
            let Some(from) = self.index(&hear.module) else {
                continue;
            };
            match self.mods[from]
                .1
                .raises
                .iter()
                .find(|r| r.event == hear.event)
            {
                None => {
                    return Err(format!(
                        "`{id}` hears `{}`, which `{}` doesn't raise",
                        hear.name, hear.module
                    ));
                }
                Some(r) if r.signature != hear.signature => {
                    return Err(format!(
                        "`{id}` was built against another `{}` than `{}` raises: build it again",
                        hear.name, hear.module
                    ));
                }
                Some(_) => {}
            }
        }
        Ok(())
    }

    /// Every mod that hears event `event` ([`super::event_id`]), in the order the
    /// mods were loaded: where the host hands an event a run told it
    /// (`guest.mods.raise`).
    pub fn hearers(&self, event: u64) -> Vec<usize> {
        (self.mods.iter().enumerate())
            .filter(|(_, (_, t))| t.hears.iter().any(|h| h.event == event))
            .map(|(i, _)| i)
            .collect()
    }

    /// Mod `id`'s index, when it is loaded.
    pub fn index(&self, id: &str) -> Option<usize> {
        self.mods.iter().position(|(m, _)| m == id)
    }

    /// Whether mod `id` is loaded: what `if mod id` asks.
    pub fn loaded(&self, id: &str) -> bool {
        self.index(id).is_some()
    }

    /// The mod that serves function `function` of unit `unit`.
    pub fn route(&self, unit: u64, function: u64) -> Result<usize, String> {
        self.mods
            .iter()
            .position(|(_, t)| {
                t.serves
                    .iter()
                    .any(|s| s.unit == unit && s.function == function)
            })
            .ok_or_else(|| format!("no mod serves function {function:016x} of unit {unit:016x}"))
    }

    /// Every unit that offers the trait `find` names, with its mod, in the order
    /// the mods were loaded.
    pub fn offers(&self, find: u64) -> Vec<(usize, u64)> {
        let mut out = Vec::new();
        for (i, (_, t)) in self.mods.iter().enumerate() {
            out.extend(
                t.offers
                    .iter()
                    .filter(|o| o.find == find)
                    .map(|o| (i, o.unit)),
            );
        }
        out
    }

    /// Mod `m` starts a run: refused when it is running already (a call back into a
    /// mod further out, which the generic backend doesn't run).
    pub fn enter(&mut self, m: usize) -> Result<(), String> {
        if self.running.contains(&m) {
            return Err(format!(
                "a call into `{}`, which is running already: a mod can't be called back into",
                self.mods[m].0
            ));
        }
        self.running.push(m);
        Ok(())
    }

    /// The innermost run ends.
    pub fn leave(&mut self) {
        self.running.pop();
    }

    /// Every run ends: after a trap, which ends the runs it unwound.
    pub fn clear(&mut self) {
        self.running.clear();
    }

    /// The mods, by index: each one's id.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.mods.iter().map(|(m, _)| m.as_str())
    }
}
