//! The host's side of calls between mods: which mod serves what, checked when each
//! is loaded, and which are running.

use std::collections::BTreeMap;

use super::CallTable;

/// How many spare instances of one mod a host may be asked for
/// ([`Router::enter_routed`]): how deep structs' functions may call each other through
/// other mods.
pub const SPARES: usize = 8;

/// A handler an event is handed to ([`Router::hearers`]): its mod's index, the id the
/// mod's `hear` is given to run it, and its name, for a message (`Bell.door.opened`,
/// after its mod's id when several run: `bells::Bell.door.opened`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hearer {
    pub module: usize,
    pub handler: u64,
    pub by: String,
}

/// What a host keeps to route calls between the mods it runs: each mod's
/// [`CallTable`], in the order they were loaded, and the runs in progress, outermost
/// first, each a mod and the handle it is about. A host:
///
/// 1. registers each mod, dependencies first, with its table and the dependencies
///    its manifest declares ([`Router::register`]), which refuses a mod that can't
///    run with the others;
/// 2. around each run it starts, [`Router::enter`]s the mod and the handle and
///    [`Router::leave`]s after;
/// 3. answers the module's `guest.mods.call` by [`Router::route`] (its
///    `guest.mods.call-struct` by [`Router::route_struct`]) then
///    [`Router::enter`] (which refuses re-entry) and the target's `serve`, then
///    [`Router::leave`]; `guest.mods.loaded` by [`Router::loaded`]; and
///    `guest.mods.things` by [`Router::offers`];
/// 4. keeps what a run tells through `guest.mods.raise` until the run that started
///    it all returns, then hands each event to the `hear` export of every handler
///    [`Router::hearers`] names, the raising mod's own among them, each a run of its
///    own, in turn. One that faults undoes its own run alone, and the rest still
///    hear.
///
/// **Handles.** A host of singletons runs one copy of each mod, so a mod is running
/// or not, whatever handle a call names ([`Router::new`]). A host that keeps a copy
/// of each unit for each handle (`guest.instances`) runs a mod on many handles at
/// once: a call onto another carrier's unit of the mod that is running is a run of
/// its own on that handle, and only a call back into a mod and handle already
/// running is refused ([`Router::by_handle`]).
///
/// **Spare instances.** A mod that is running can't be called back into, but a struct's
/// function holds nothing of its mod's: [`Router::enter_routed`] says which spare
/// instance of the mod runs it. A host that makes none [`Router::enter`]s every call, and
/// a mod's own struct it handed to another mod can't be asked anything there.
#[derive(Clone, Debug, Default)]
pub struct Router {
    mods: Vec<(String, CallTable)>,
    running: Vec<(usize, u64)>,
    by_handle: bool,
}

impl Router {
    /// A router with no mod, for a host of singletons: a mod runs about one handle.
    pub fn new() -> Router {
        Router::default()
    }

    /// A router with one mod, `id`, registered with its `table` and no
    /// dependencies, for a host of singletons that runs a mod alone. A mod alone is
    /// registered as any mod is: `guest.mods.things` lists its own units that offer a
    /// trait ([`Router::offers`]), so `world.all(Trait)` finds them.
    pub fn alone(id: &str, table: CallTable) -> Result<Router, String> {
        let mut r = Router::new();
        r.register(id, &BTreeMap::new(), table)?;
        Ok(r)
    }

    /// A router with no mod, for a host that keeps a copy of each unit for each
    /// handle: a mod runs about many, and is running on each it was entered on.
    pub fn by_handle() -> Router {
        Router {
            by_handle: true,
            ..Router::default()
        }
    }

    /// Load mod `id` with the table `table` its build gave, `deps` the mods its
    /// manifest declares, each with whether it is optional: its index, or why it
    /// can't run with the mods loaded before it. Refused: a call into a mod it
    /// doesn't declare, into a required dependency that isn't loaded, or of a
    /// function its dependency doesn't serve with the signature it was built
    /// against. A call into an optional dependency that isn't loaded is the code's
    /// to guard with `if mod`. Refused too: a mod offering a trait for a unit another
    /// mod already offers it for ([`Router::check_offers`]).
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
        self.check_offers(id, &table)?;
        self.mods.push((id.to_string(), table));
        Ok(self.mods.len() - 1)
    }

    /// That no loaded mod offers a trait for a unit that mod `id` offers it for too: a
    /// unit offers a trait once, whichever mod declares the offer (its own, or a glue
    /// mod's `extend dep.Unit: Trait`). The whole trait is compared, by its key, so
    /// two mods that each write a different function of it and leave the rest to its
    /// defaults never mix.
    fn check_offers(&self, id: &str, table: &CallTable) -> Result<(), String> {
        for offer in &table.offers {
            let first = self.mods.iter().find(|(_, t)| {
                (t.offers.iter()).any(|o| o.unit == offer.unit && o.trait_key == offer.trait_key)
            });
            if let Some((first, _)) = first {
                return Err(format!(
                    "`{id}` and `{first}` both offer `{}` for one unit: a unit offers a trait \
                     once, and `{first}` was loaded first",
                    offer.trait_key
                ));
            }
        }
        Ok(())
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
        // A trait's event is heard from whatever offers the trait, in a mod the
        // hearer may never have heard of: its id names the trait's shape, so a raise
        // of another shape is never heard, and nothing is checked of who raises it.
        for hear in table.hears.iter().filter(|h| !h.of_trait) {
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

    /// Every handler that hears event `event`, told by a run of mod `from`
    /// (`guest.mods.raise`): where the host hands it. The raising mod's own come first,
    /// then the other mods' in the order they were loaded, each mod's in the order it
    /// declares them.
    pub fn hearers(&self, from: usize, event: u64) -> Vec<Hearer> {
        let several = self.mods.len() > 1;
        let hearer = |module: usize, handler: u64, by: &str| Hearer {
            module,
            handler,
            by: match several {
                true => format!("{}::{by}", self.mods[module].0),
                false => by.to_string(),
            },
        };
        let own = (self.mods.get(from).into_iter())
            .flat_map(|(_, t)| &t.hears_own)
            .filter(|h| h.event == event)
            .map(|h| hearer(from, h.handler, &h.by));
        let others = (self.mods.iter().enumerate())
            .filter(|(m, _)| *m != from)
            .flat_map(|(m, (_, t))| t.hears.iter().map(move |h| (m, h)))
            .filter(|(_, h)| h.event == event)
            .map(|(m, h)| hearer(m, h.handler, &h.by));
        own.chain(others).collect()
    }

    /// Mod `id`'s index, when it is loaded.
    pub fn index(&self, id: &str) -> Option<usize> {
        self.mods.iter().position(|(m, _)| m == id)
    }

    /// Whether mod `id` is loaded: what `if mod id` asks.
    pub fn loaded(&self, id: &str) -> bool {
        self.index(id).is_some()
    }

    /// Where a call of function `function` of unit `unit`, about `handle`, goes: the
    /// mod that serves it to other mods; the innermost running mod, when it is one of
    /// that mod's own that its code calls onto another carrier (an `own` line); or,
    /// for a trait's function the offer `unit` leaves out, the trait's mod's default
    /// (a `default` line), the offering thing its receiver ([`Routed`]).
    pub fn route(&self, unit: u64, function: u64, handle: u64) -> Result<Routed, String> {
        let is = |s: &super::Served| s.unit == unit && s.function == function;
        let to = |module| Routed {
            module,
            unit,
            function,
            receiver: Vec::new(),
            skip: 0,
            not_served: false,
            of_value: false,
        };
        if let Some(m) = self.mods.iter().position(|(_, t)| t.serves.iter().any(is)) {
            return Ok(to(m));
        }
        if let Some(&(m, _)) = self.running.last()
            && self.mods.get(m).is_some_and(|(_, t)| t.owns.iter().any(is))
        {
            return Ok(to(m));
        }
        // The traits the offer offers, and the mod that serves one's default of the
        // function.
        let finds: Vec<u64> = (self.mods.iter())
            .flat_map(|(_, t)| t.offers.iter())
            .filter(|o| o.unit == unit)
            .map(|o| o.find)
            .collect();
        let default = self.mods.iter().enumerate().find_map(|(m, (_, t))| {
            t.defaults
                .iter()
                .find(|d| d.function == function && finds.contains(&d.unit))
                .map(|d| (m, d.unit))
        });
        let Some((module, find)) = default else {
            return Err(format!(
                "no mod serves function {function:016x} of unit {unit:016x}"
            ));
        };
        // The receiver: the thing, an entity's (case 0), its handle, its offer and its
        // lasting id, which a generic host's handle is (`docs/reference/value-encoding.md`).
        let mut thing = patina_wire::Writer::new();
        for v in [0, handle, unit, handle] {
            thing.varint(v);
        }
        Ok(Routed {
            module,
            unit: find,
            function,
            receiver: thing.into_bytes(),
            skip: 0,
            not_served: self.running.last().is_some_and(|&(m, _)| m == module),
            of_value: false,
        })
    }

    /// Where a call through a trait value goes, of function `function` (a trait's
    /// [`super::method_id`]) on the struct `key` names (`<namespace>::<Name>`), `args`
    /// the call's bytes: the struct's fields, their length first, then the call's
    /// arguments (`guest.mods.call-struct`). The mod that serves the struct's
    /// function; or, for one the struct leaves out, the trait's mod's default for a
    /// value (a `default` line by [`super::value_default_id`]), the value, keyed, its
    /// receiver in place of the fields ([`Routed`]).
    pub fn route_struct(&self, key: &str, function: u64, args: &[u8]) -> Result<Routed, String> {
        let unit = super::struct_offer_id(key);
        let is = |s: &super::Served| s.unit == unit && s.function == function;
        if let Some(module) = self.mods.iter().position(|(_, t)| t.serves.iter().any(is)) {
            return Ok(Routed {
                module,
                unit,
                function,
                receiver: Vec::new(),
                skip: 0,
                not_served: false,
                of_value: true,
            });
        }
        // The traits the struct offers, and the mod that serves one's default of the
        // function for a value.
        let defaults: Vec<u64> = (self.mods.iter())
            .flat_map(|(_, t)| t.structs.iter())
            .filter(|o| o.unit == unit)
            .map(|o| super::value_default_id(o.find))
            .collect();
        let default = self.mods.iter().enumerate().find_map(|(m, (_, t))| {
            t.defaults
                .iter()
                .find(|d| d.function == function && defaults.contains(&d.unit))
                .map(|d| (m, d.unit))
        });
        let Some((module, values)) = default else {
            return Err(format!(
                "no mod serves function {function:016x} of struct `{key}`"
            ));
        };
        // The receiver: the trait value, its key then its bytes (the fields after
        // their length), in place of the fields.
        let mut fields = patina_wire::Reader::new(args);
        let n = fields
            .length()
            .map_err(|e| format!("a call on struct `{key}` whose fields don't read: {e}"))?;
        let skip = fields.position() + n;
        let held = args
            .get(..skip)
            .ok_or_else(|| format!("a call on struct `{key}` whose fields don't read"))?;
        let mut value = patina_wire::Writer::new();
        value.text(key);
        value.length(held.len());
        value.raw(held);
        Ok(Routed {
            module,
            unit: values,
            function,
            receiver: value.into_bytes(),
            skip,
            not_served: self.running.last().is_some_and(|&(m, _)| m == module),
            of_value: true,
        })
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

    /// Mod `m` starts a run about `handle`: refused when it is running already (a
    /// call back into a run further out, which the generic backend doesn't make).
    /// On a host of singletons the handle is no matter: the mod's one copy is
    /// running or not.
    pub fn enter(&mut self, m: usize, handle: u64) -> Result<(), String> {
        let handle = if self.by_handle { handle } else { 0 };
        if self.running.contains(&(m, handle)) {
            let on = match self.by_handle {
                true => format!(" on handle {handle}"),
                false => String::new(),
            };
            return Err(format!(
                "a call into `{}`{on}, which is running already: a run can't be called back into",
                self.mods[m].0
            ));
        }
        self.running.push((m, handle));
        Ok(())
    }

    /// The run a routed call starts, about `handle`: which instance of its mod runs it, 0
    /// for the mod's own, whose state it is, and `n` for the `n`th spare one. Only a call
    /// of a value's function ([`Routed::of_value`]) runs on a spare, when its mod is
    /// running already (it handed its own struct to the mod that calls it); any other is
    /// refused then, as [`Router::enter`] refuses it. A spare has no state to keep: the
    /// host keeps nothing its run saved, and [`Router::leave`]s it as any.
    pub fn enter_routed(&mut self, to: &Routed, handle: u64) -> Result<usize, String> {
        let n = (self.running.iter())
            .filter(|(m, _)| *m == to.module)
            .count();
        if !to.of_value || n == 0 {
            self.enter(to.module, handle)?;
            return Ok(0);
        }
        if n > SPARES {
            return Err(format!(
                "structs' functions of `{}` call each other more than {SPARES} deep through other mods",
                self.mods[to.module].0
            ));
        }
        self.running.push((to.module, handle));
        Ok(n)
    }

    /// How many runs are in progress: the depth a call the host answers now runs at,
    /// which picks the instance of a pool it runs on.
    pub fn depth(&self) -> usize {
        self.running.len()
    }

    /// The run in progress the host is answering now, the innermost: its mod and
    /// handle (0 on a host of singletons). None between runs.
    pub fn innermost(&self) -> Option<(usize, u64)> {
        self.running.last().copied()
    }

    /// The innermost run ends.
    pub fn leave(&mut self) {
        self.running.pop();
    }

    /// Every run ends: after a trap, which ends the runs it unwound.
    pub fn clear(&mut self) {
        self.running.clear();
    }

    /// What mod `m` said of a fault of its code (its file and line, then why), with the
    /// mod named when there are others: each has a `scripts/main.pta`.
    pub fn said_by(&self, m: usize, said: String) -> String {
        match self.mods.get(m) {
            Some((id, _)) if self.mods.len() > 1 => format!("in `{id}`, {said}"),
            _ => said,
        }
    }

    /// The mods, by index: each one's id.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.mods.iter().map(|(m, _)| m.as_str())
    }
}

/// Where a call goes ([`Router::route`]): the mod that serves it, and the unit and
/// function the host calls its `serve` with, its arguments' bytes after `receiver`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Routed {
    /// The mod, by its index.
    pub module: usize,
    /// The unit `serve` is called with: the call's own, or, for a trait's default,
    /// the trait's [`super::find_id`].
    pub unit: u64,
    /// The function `serve` is called with.
    pub function: u64,
    /// Bytes the call's arguments follow: a trait default's receiver, the offering
    /// thing or value; empty for any other call.
    pub receiver: Vec<u8>,
    /// How many of the call's bytes the receiver stands in for: a struct's fields,
    /// when a value default is its receiver ([`Router::route_struct`]); else 0.
    pub skip: usize,
    /// The call is of a default of the innermost running mod, which can't be called
    /// back into: the host answers [`super::NOT_SERVED`] (a failure of no bytes),
    /// enters nothing, and the caller runs its default itself.
    pub not_served: bool,
    /// The function is a struct's, or a trait's default for a value: it reads its value
    /// and nothing of its mod's, so a spare instance of the mod can run it while the mod
    /// is running ([`Router::enter_routed`]).
    pub of_value: bool,
}

impl Routed {
    /// The bytes `serve` is given: the receiver's, then the call's `args` past what
    /// the receiver stands in for.
    pub fn args(&self, args: &[u8]) -> Vec<u8> {
        let mut out = self.receiver.clone();
        out.extend_from_slice(args.get(self.skip..).unwrap_or_default());
        out
    }
}
