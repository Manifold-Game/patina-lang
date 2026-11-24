//! A thing a hit can kill, for the tests where a player's kill is what happens
//! (`base_happenings.rs`, `base_questbook.rs`): base-quests' stream is told a kill
//! only by a body that made one. A module of its own, not `support`'s: `support` is
//! in every test binary, the timed gates' included.
#![allow(dead_code)]

use std::path::Path;

use manifold_mod_test::{Client, Server};

use crate::support::{durable, position, spawn, write};

/// The prey, `<ns>:prey`, in the mod at `dir` (whose namespace is `ns`): a health
/// stat of the mod's own and an archetype that takes damage, so the engine's damage
/// pipeline kills it and names its killer.
pub fn declare(dir: &Path, ns: &str) {
    write(
        dir,
        "data/stats/health.ron",
        &format!(
            "[
    Stat(id: \"{ns}:max_health\", base: 20.0, min: 1.0, max: 1000.0),
    Stat(id: \"{ns}:health\", kind: Resource(max: \"{ns}:max_health\",
         on_max_change: KeepFraction), base: 20.0, min: 0.0, max: 1000.0),
]
"
        ),
    );
    write(
        dir,
        "data/archetypes/prey.ron",
        &format!(
            "Archetype(id: \"{ns}:prey\", persistence: Session, components: {{
    \"manifold-sim:position\": (), \"manifold-sim:yaw\": (),
    \"manifold-gameplay:stats\": (base: {{ \"{ns}:max_health\": 20.0 }}),
    \"manifold-gameplay:damage-receiver\": (resource: \"{ns}:health\",
        death: (corpse: Linger(ticks: 5), despawn: AfterCorpse)),
}})
"
        ),
    );
}

/// A `<ns>:prey` ([`declare`]) beside `body`, dealt lethal damage with `player`'s
/// body as the attacker, through the damage pipeline (`Server::kill_as`): the body
/// hears `killed`. The death lands in a tick or two; the caller steps.
pub fn kill(server: &mut Server, player: &Client, body: u64, ns: &str) {
    let at = position(server, body);
    let prey = spawn(server, &format!("{ns}:prey"), at + glam::Vec3::X * 2.0);
    let prey = durable(server, prey);
    server.kill_as(prey, player).unwrap();
}
