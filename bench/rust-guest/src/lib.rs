//! The speed benchmark's Rust wasm guest (`docs/performance.md`).
//!
//! The Patina mod's six timed components, written as a Rust mod author writes them
//! with the engine's SDK: each a component with an entity timer due every tick
//! (`manifold:core/timers`, the interface Patina's `on every` lowers to), all run by
//! one timer system. A kernel's body is `bench/kernels`, the same source the native
//! row runs; its answer is kept in the component, as the Patina mod keeps it in a
//! `sync var`.
//!
//! `Scout` is the gameplay workload: each tick a scout finds the markers within
//! 12 m of it (`Entities::offering`, what Patina's `entity.nearby` lowers to), reads
//! each one's position, and keeps how many it found and how far the nearest is.
//! `Idle` is a timer that only counts: the dispatch's own cost.

use manifold_sdk::prelude::*;
use manifold_sdk::substrate::Component;
use manifold_sdk::substrate::entity::{
    Entities, EntityQueryFilter, OfferingOf, QueryShape, WorldSpaceId,
};
use manifold_sdk::substrate::script::{EntityTimerDecl, ScriptDecls};
use manifold_sdk::substrate::timers;
use patina_bench_kernels as kernels;
use serde::{Deserialize, Serialize};

macro_rules! answer {
    ($name:ident, $id:literal) => {
        /// A kernel's component: its last answer.
        #[derive(Serialize, Deserialize, BridgedComponent, NovelComponentSchema, Default)]
        #[resource(id = $id)]
        pub struct $name {
            pub result: i64,
        }
    };
}

answer!(Ints, "rust-bench:ints");
answer!(Floats, "rust-bench:floats");
answer!(Structs, "rust-bench:structs");
answer!(Maps, "rust-bench:maps");
answer!(Strings, "rust-bench:strings");

/// The dispatch alone: a timer whose body counts its runs.
#[derive(Serialize, Deserialize, BridgedComponent, NovelComponentSchema, Default)]
#[resource(id = "rust-bench:idle")]
pub struct Idle {
    pub runs: i64,
}

/// What a scout found on its last run.
#[derive(Serialize, Deserialize, BridgedComponent, NovelComponentSchema, Default)]
#[resource(id = "rust-bench:scout")]
pub struct Scout {
    pub seen: i64,
    pub closest: f64,
}

/// Something for scouts to find.
#[derive(Serialize, Deserialize, BridgedComponent, NovelComponentSchema, Default)]
#[resource(id = "rust-bench:marker")]
pub struct Marker {
    pub kind: i64,
}

/// How far a scout looks.
const RANGE: f32 = 12.0;
/// The most one search hands back (the engine's cap for one call, as Patina asks).
const MAX_FOUND: u32 = 4096;

/// The timers, by id, and the components they are declared on.
const TIMERS: [(u32, &str, &str); 7] = [
    (1, "rust-bench:ints", "Ints.every tick"),
    (2, "rust-bench:floats", "Floats.every tick"),
    (3, "rust-bench:structs", "Structs.every tick"),
    (4, "rust-bench:maps", "Maps.every tick"),
    (5, "rust-bench:strings", "Strings.every tick"),
    (6, "rust-bench:idle", "Idle.every tick"),
    (7, "rust-bench:scout", "Scout.every tick"),
];

fn decls() -> ScriptDecls {
    ScriptDecls {
        entity_timers: TIMERS
            .iter()
            .map(|&(id, component, name)| EntityTimerDecl {
                id,
                component: component.into(),
                name: name.into(),
                line: 0,
            })
            .collect(),
        timer_system: "run_timers".into(),
        ..Default::default()
    }
}

manifold_sdk::substrate::declare_script!(decls);

/// Set `entity`'s answer in `query` to `f()`.
fn answer<T: Component>(query: &mut QueryMut<T>, entity: u64, set: impl FnOnce(&mut T)) {
    if let Some((_, value)) = query.iter_mut().find(|(e, _)| *e == entity) {
        set(value);
    }
}

/// One scout's run: find the markers in range, read where each is, keep the nearest.
fn scout(entities: &Entities, me: u64, marker: u64) -> Option<(i64, f64)> {
    let here = entities.position(me).ok()??;
    let found = entities
        .offering(
            &OfferingOf::Components(vec![marker]),
            Some(WorldSpaceId::DEFAULT),
            Some(QueryShape::Sphere {
                center: here,
                radius: RANGE,
            }),
            &EntityQueryFilter {
                include_players: true,
                ..Default::default()
            },
            MAX_FOUND,
        )
        .ok()?;
    let mut closest: Option<f64> = None;
    for thing in &found {
        if let Ok(Some(at)) = entities.position(thing.entity) {
            let d = (at - here).length();
            if closest.is_none_or(|c| d < c) {
                closest = Some(d);
            }
        }
    }
    Some((found.len() as i64, closest.unwrap_or(0.0)))
}

/// The timer system (`ScriptDecls.timer_system`): the host calls it on a tick where
/// one of the mod's timers is due. Every timer runs again a tick later.
#[system(ServerTick, entity(read))]
#[allow(clippy::too_many_arguments)]
fn run_timers(
    mut ints: QueryMut<Ints>,
    mut floats: QueryMut<Floats>,
    mut structs: QueryMut<Structs>,
    mut maps: QueryMut<Maps>,
    mut strings: QueryMut<Strings>,
    mut idle: QueryMut<Idle>,
    mut scouts: QueryMut<Scout>,
    entities: Entities,
) {
    let marker = Marker::TYPE_ID;
    for timer in timers::take_due(u32::MAX) {
        if !timer.starting() {
            let e = timer.entity;
            match timer.timer {
                1 => answer(&mut ints, e, |c| c.result = (kernels::KERNELS[0].1)()),
                2 => answer(&mut floats, e, |c| c.result = (kernels::KERNELS[1].1)()),
                3 => answer(&mut structs, e, |c| c.result = (kernels::KERNELS[2].1)()),
                4 => answer(&mut maps, e, |c| c.result = (kernels::KERNELS[3].1)()),
                5 => answer(&mut strings, e, |c| c.result = (kernels::KERNELS[4].1)()),
                6 => answer(&mut idle, e, |c| c.runs += 1),
                7 => {
                    if let Some((seen, closest)) = scout(&entities, e, marker) {
                        answer(&mut scouts, e, |s| {
                            s.seen = seen;
                            s.closest = closest;
                        });
                    }
                }
                _ => {}
            }
        }
        let _ = timers::ran(&timer, 1);
    }
}

#[derive(Default)]
#[mod_entry(exports(systems))]
pub struct RustBench;

impl Plugin for RustBench {
    const ID: &'static str = "rust-bench";

    fn build(&self, app: &mut ModApp) {
        let server = || ReplicationWire::ServerOnly;
        app.add_component::<Ints>("ints", server(), &Ints::default())
            .add_component::<Floats>("floats", server(), &Floats::default())
            .add_component::<Structs>("structs", server(), &Structs::default())
            .add_component::<Maps>("maps", server(), &Maps::default())
            .add_component::<Strings>("strings", server(), &Strings::default())
            .add_component::<Idle>("idle", server(), &Idle::default())
            .add_component::<Scout>("scout", server(), &Scout::default())
            .add_component::<Marker>("marker", server(), &Marker::default())
            .add_systems(systems![run_timers]);
    }
}
