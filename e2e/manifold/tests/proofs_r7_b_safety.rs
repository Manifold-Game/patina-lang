//! Safety is the host's (decision-proofs, unit r7/proofs-4, part b): what a mod may do
//! without asking, whom an event reaches, and whose a cooldown is.
//!
//! - `a_game_mod_holds_the_script_host_nodes_by_default`: a game mod listing nothing
//!   tells a player, makes a team and opens a world.
//! - `a_mod_not_granted_the_nodes_is_refused_them`: the same mod taken out of the
//!   engine's game modules: each of the three is refused; listing them in its `uses`
//!   (the operator's grant at install), it may again.
//! - `a_handler_hears_only_the_keys_it_declares`: a dependent hearing a provider's
//!   `rang` runs for `rang` and not for its `chimed`.
//! - `an_entity_handler_hears_only_about_its_components_entities`: a use of an entity
//!   carrying none of a mod's components runs none of its handlers.
//! - `each_mod_holds_its_own_32_cooldowns_keyed_by_its_id`: two mods starting the same
//!   32 keys on one entity hold 64 between them, each key under its mod's id, and each
//!   mod's 33rd is refused.
//! - `a_base_packs_cooldown_is_its_callers`: games calling base-logic's `Cooldown`
//!   start cooldowns that are each game's own (scoped by the chain's first caller,
//!   engine E12 option a): 32 each, a 33rd refused, none base-logic's.

mod proofs_r7_b_rig;
mod support;

use manifold_gameplay::reaction::{CooldownKey, ReactionCooldowns};
use proofs_r7_b_rig::{Mod, Rig, archetype, rig, rig_between};

const MANAGER: &str = "patina-r7-proofs-4-b-manager";

const MANAGER_SCRIPT: &str = "pub component Crew {
    sync var n = 0
}

component Teller {
    sync var told = 0

    on use(user: Player) {
        user.tell(\"Hello.\")
        told += 1
    }
}

component Former {
    sync var made = 0

    on use(user: Player) {
        let t = world.create_team(Crew) ?? return
        made += 1
    }
}

component Opener {
    sync var opened = 0

    on use(user: Player) {
        let w = realm.open_world(@patina-r7-proofs-4-b-manager:vault)
        opened += 1
    }
}
";

const MANAGER_FILES: &[(&str, &str)] = &[
    (
        "data/team_kinds/kinds.ron",
        "[\n    TeamKind(id: \"patina-r7-proofs-4-b-manager:crew\", allied: true, per_player: One, seen_by: Everyone, scope: Experience),\n]\n",
    ),
    (
        "data/world_kinds/vault.ron",
        "WorldKind(\n    id: \"patina-r7-proofs-4-b-manager:vault\",\n    lifetime: Instance,\n    open: OnDemand,\n)\n",
    ),
];

fn managed(toml: &str, strip: bool) -> (Rig, [u64; 3]) {
    let m = Mod {
        id: MANAGER,
        deps: &[],
        toml,
        script: MANAGER_SCRIPT,
        files: MANAGER_FILES,
    };
    let things = ["teller", "former", "opener"].map(|n| {
        archetype(
            n,
            &[&format!("{MANAGER}:{n}"), &format!("{MANAGER}:{n}--public")],
        )
    });
    let mut r = rig_between(&[m], &[], &things, |_| {});
    if strip {
        // Not one of the experience's game modules: the engine's own record of them.
        r.server
            .with_world(|world| {
                world
                    .resource_mut::<manifold_wasm_host_core::script_host::ScriptRegistry>()
                    .game_modules
                    .retain(|m| m != MANAGER);
            })
            .unwrap();
    }
    let ids = [
        r.spawn("teller", 1.0),
        r.spawn("former", 2.0),
        r.spawn("opener", 3.0),
    ];
    r.ticks(2);
    (r, ids)
}

/// Each of the three used once: the vars it counted after its call.
fn try_all(r: &mut Rig, ids: [u64; 3]) -> [i64; 3] {
    let mut out = [0; 3];
    for (i, (id, n)) in ids.iter().zip(["teller", "former", "opener"]).enumerate() {
        r.use_on(*id);
        out[i] = r.ints(*id, &format!("{MANAGER}:{n}--public"))[0];
    }
    out
}

/// [X; script-host-access spec decision 13] An experience's own game mod holds
/// `message.send`, `team.manage` and `world.manage` without listing them.
#[test]
fn a_game_mod_holds_the_script_host_nodes_by_default() {
    let (mut r, ids) = managed("", false);
    assert_eq!(try_all(&mut r, ids), [1, 1, 1], "told, made and opened");
    let n = r.notices();
    assert!(n.is_empty(), "no problem: {n:#?}");
    r.server.shutdown().unwrap();
}

/// A mod that is not one of the game's own and isn't granted the nodes is refused
/// each at the call; with them in its `uses` (granted at install) it may.
#[test]
fn a_mod_not_granted_the_nodes_is_refused_them() {
    let (mut r, ids) = managed("", true);
    assert_eq!(try_all(&mut r, ids), [0, 0, 0], "each refused");
    let n = r.notices();
    eprintln!("{n:#?}");
    assert!(
        n.len() >= 2,
        "the refusals that fail the run are its problems: {n:#?}"
    );
    r.server.shutdown().unwrap();

    let (mut r, ids) = managed(
        "[permissions]\nuses = [\"message.send\", \"team.manage\", \"world.manage\"]\n",
        true,
    );
    assert_eq!(
        try_all(&mut r, ids),
        [1, 1, 1],
        "granted, each goes through"
    );
    let n = r.notices();
    assert!(n.is_empty(), "no problem: {n:#?}");
    r.server.shutdown().unwrap();
}

const BELL: &str = "patina-r7-proofs-4-b-bell";
const EAR: &str = "patina-r7-proofs-4-b-ear";

fn as_strs(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

fn bells() -> Rig {
    let bell = Mod {
        id: BELL,
        deps: &[],
        toml: "",
        script: "pub component Bell {
    pub event rang()
    pub event chimed()

    pub fn ring() {
        emit rang
    }

    pub fn chime() {
        emit chimed
    }
}

component Ringer {
    needs bell: Bell

    on use(user: Entity) {
        bell.ring()
    }
}

component Chimer {
    needs bell: Bell

    on use(user: Entity) {
        bell.chime()
    }
}

component Lonely {
    sync var uses = 0

    on use(user: Entity) {
        uses += 1
    }
}
",
        files: &[],
    };
    let ear = Mod {
        id: EAR,
        deps: &[BELL],
        toml: "",
        script: "component Ear {
    needs bell: Bell
    sync var heard = 0

    on bell.rang {
        heard += 1
    }
}

component Deaf {
    sync var uses = 0

    on use(user: Entity) {
        uses += 1
    }
}
",
        files: &[],
    };
    let bell_parts = |striker: &str| {
        vec![
            format!("{BELL}:bell"),
            format!("{BELL}:{striker}"),
            format!("{EAR}:ear"),
            format!("{EAR}:ear--public"),
        ]
    };
    let ringer = bell_parts("ringer");
    let chimer = bell_parts("chimer");
    rig(
        &[bell, ear],
        &[],
        &[
            archetype("ringer", &as_strs(&ringer)),
            archetype("chimer", &as_strs(&chimer)),
            archetype(
                "lonely",
                &[&format!("{BELL}:lonely"), &format!("{BELL}:lonely--public")],
            ),
            archetype(
                "deaf",
                &[&format!("{EAR}:deaf"), &format!("{EAR}:deaf--public")],
            ),
        ],
    )
}

/// How many more times each of `module`'s systems ran over `f` than over as many
/// ticks of nothing (`ticks`, what `f` steps): the runs `f` caused.
fn caused(r: &mut Rig, module: &str, ticks: u32, f: impl FnOnce(&mut Rig)) -> Vec<(String, i64)> {
    let a = r.runs(module);
    r.ticks(ticks);
    let b = r.runs(module);
    f(r);
    let c = r.runs(module);
    let at = |v: &[(String, u64)], name: &str| {
        v.iter()
            .find(|(n, _)| n == name)
            .map_or(0, |(_, c)| *c as i64)
    };
    let mut out = Vec::new();
    for (name, _) in &c {
        let idle = at(&b, name) - at(&a, name);
        let busy = at(&c, name) - at(&b, name);
        if busy != idle {
            out.push((name.clone(), busy - idle));
        }
    }
    eprintln!("{module} rows: {c:?}; caused: {out:?}");
    out
}

/// A handler declares the event keys it hears, and hears only those: the ear, a
/// dependent naming the bell's `rang`, runs nothing for its `chimed` (a public event of
/// a mod it depends on), and runs for `rang`.
#[test]
fn a_handler_hears_only_the_keys_it_declares() {
    let mut r = bells();
    let chimer = r.spawn("chimer", 1.0);
    let ringer = r.spawn("ringer", -1.0);
    r.ticks(4);
    let body = r.body;
    let chimed = caused(&mut r, EAR, 4, |r| {
        support::use_entity(&mut r.server, body, chimer);
        r.ticks(4);
    });
    assert!(
        chimed.is_empty(),
        "nothing of the ear's ran for `chimed`: {chimed:?}"
    );
    assert_eq!(r.ints(chimer, &format!("{EAR}:ear--public")), [0]);
    let rang = caused(&mut r, EAR, 4, |r| {
        support::use_entity(&mut r.server, body, ringer);
        r.ticks(4);
    });
    assert!(!rang.is_empty(), "the ear ran for `rang`");
    assert_eq!(
        r.ints(ringer, &format!("{EAR}:ear--public")),
        [1],
        "and heard it"
    );
    let n = r.notices();
    assert!(n.is_empty(), "no problem: {n:#?}");
    r.server.shutdown().unwrap();
}

/// A declared entity handler hears only about entities carrying its component: a use
/// of the bell's lonely thing runs the bell's `use` and nothing of the ear's, whose
/// `Deaf` hears uses too; a use of the ear's deaf thing runs the ear's.
#[test]
fn an_entity_handler_hears_only_about_its_components_entities() {
    let mut r = bells();
    let lonely = r.spawn("lonely", 1.0);
    let deaf = r.spawn("deaf", -1.0);
    r.ticks(4);
    let body = r.body;
    let not_ours = caused(&mut r, EAR, 4, |r| {
        support::use_entity(&mut r.server, body, lonely);
        r.ticks(4);
    });
    assert!(not_ours.is_empty(), "the ear ran nothing: {not_ours:?}");
    assert_eq!(r.ints(lonely, &format!("{BELL}:lonely--public")), [1]);
    let ours = caused(&mut r, EAR, 4, |r| {
        support::use_entity(&mut r.server, body, deaf);
        r.ticks(4);
    });
    assert!(!ours.is_empty(), "the ear ran for its own entity");
    assert_eq!(r.ints(deaf, &format!("{EAR}:deaf--public")), [1]);
    r.server.shutdown().unwrap();
}

/// The engine's cooldowns on `entity` running now whose key is `owner`'s (`<owner>:…`).
fn running_of(r: &mut Rig, entity: u64, owner: &str) -> usize {
    let owner = CooldownKey::of(&format!("{owner}:x")).owner();
    r.server
        .with_world(move |world| {
            let tick = world.resource::<manifold_server_state::WorldTime>().tick;
            world
                .hecs_ref()
                .get::<&manifold_ecs::Tracked<ReactionCooldowns>>(
                    manifold_ecs::Entity::from_bits(entity).unwrap().0,
                )
                .map(|c| c.get().running_of(owner, tick).len())
                .unwrap_or(0)
        })
        .unwrap()
}

/// How many times the feed has problem `id`: one, or its latest repeat's count.
fn times(r: &mut Rig, id: u64) -> u32 {
    use manifold_wasm_host_core::diagnostics::FeedRecord;
    r.server
        .with_world(move |world| {
            world
                .resource::<manifold_wasm_host_core::diagnostics::ScriptFeedLog>()
                .backlog()
                .into_iter()
                .filter_map(|(_, rec)| match rec {
                    FeedRecord::Repeated { problem, count, .. } if problem == id => Some(count),
                    _ => None,
                })
                .max()
                .unwrap_or(1)
        })
        .unwrap()
}

/// Whether `entity` holds the cooldown keyed `key` in full.
fn holds(r: &mut Rig, entity: u64, key: &str) -> bool {
    let key = CooldownKey::of(key);
    r.server
        .with_world(move |world| {
            world
                .hecs_ref()
                .get::<&manifold_ecs::Tracked<ReactionCooldowns>>(
                    manifold_ecs::Entity::from_bits(entity).unwrap().0,
                )
                .is_ok_and(|c| c.get().get(key).is_some())
        })
        .unwrap()
}

const COOL_A: &str = "patina-r7-proofs-4-b-cool-a";
const COOL_B: &str = "patina-r7-proofs-4-b-cool-b";

fn charger(id: &'static str) -> Mod<'static> {
    Mod {
        id,
        deps: &[],
        toml: "",
        script: "component Charger {
    sync var phase = 0
    sync var running = 0

    on use(user: Entity) {
        phase += 1
        if phase == 1 {
            for i in 0 until 32 {
                entity.start_cooldown(\"charge_{i}\", for: 60s)
            }
        } else if phase == 2 {
            running = 0
            for i in 0 until 33 {
                if !entity.cooldown_ready(\"charge_{i}\") {
                    running += 1
                }
            }
        } else {
            entity.start_cooldown(\"charge_32\", for: 60s)
        }
    }
}
",
        files: &[],
    }
}

/// Cooldown keys are the calling mod's: the host keys `charge_0` under the mod's id, so
/// two mods naming the same keys on one entity hold two cooldowns each, and the cap of
/// 32 is per mod per entity: 64 run at once, and each mod's 33rd is refused.
#[test]
fn each_mod_holds_its_own_32_cooldowns_keyed_by_its_id() {
    let mut r = rig(
        &[charger(COOL_A), charger(COOL_B)],
        &[],
        &[archetype(
            "coil",
            &[
                &format!("{COOL_A}:charger"),
                &format!("{COOL_A}:charger--public"),
                &format!("{COOL_B}:charger"),
                &format!("{COOL_B}:charger--public"),
            ],
        )],
    );
    let coil = r.spawn("coil", 1.0);
    r.ticks(2);
    r.use_on(coil);
    r.use_on(coil);
    let n = r.notices();
    assert!(n.is_empty(), "64 started, no problem: {n:#?}");
    assert_eq!(r.ints(coil, &format!("{COOL_A}:charger--public")), [2, 32]);
    assert_eq!(r.ints(coil, &format!("{COOL_B}:charger--public")), [2, 32]);
    assert_eq!(running_of(&mut r, coil, COOL_A), 32);
    assert_eq!(running_of(&mut r, coil, COOL_B), 32);
    assert!(holds(&mut r, coil, &format!("{COOL_A}:charge_0")));
    assert!(holds(&mut r, coil, &format!("{COOL_B}:charge_0")));
    assert!(!holds(&mut r, coil, "charge_0"), "never the bare key");
    r.use_on(coil);
    let n = r.notices();
    eprintln!("{n:#?}");
    assert_eq!(
        n.len(),
        2,
        "each mod's 33rd refused, its own problem: {n:#?}"
    );
    assert!(
        n.iter()
            .any(|p| p.starts_with(COOL_A) && p.contains("charge_32"))
    );
    assert!(
        n.iter()
            .any(|p| p.starts_with(COOL_B) && p.contains("charge_32"))
    );
    assert_eq!(running_of(&mut r, coil, COOL_A), 32);
    assert_eq!(running_of(&mut r, coil, COOL_B), 32);
    r.server.shutdown().unwrap();
}

const GAME_A: &str = "patina-r7-proofs-4-b-game-a";
const GAME_B: &str = "patina-r7-proofs-4-b-game-b";

fn striker(id: &'static str) -> Mod<'static> {
    Mod {
        id,
        deps: &["base-logic = \"^0.5\""],
        toml: "",
        script: "component Striker {
    needs cd: Cooldown
    sync var phase = 0

    on use(user: Entity) {
        phase += 1
        if phase == 1 {
            for i in 0 until 32 {
                cd.start_for(user, group: \"g{i}\", for: 60s)
            }
        } else {
            cd.start_for(user, group: \"g32\", for: 60s)
        }
    }
}
",
        files: &[],
    }
}

/// A cooldown base-logic's `Cooldown` starts for a game is the game's: the host scopes
/// it by the call chain's first caller (engine E12, option a), so each game holds its
/// own 32 on the player's body through the same pack, none of them base-logic's, and
/// each game's 33rd is refused.
#[test]
fn a_base_packs_cooldown_is_its_callers() {
    let base = support::base_packs(&["base-logic"]);
    let mut r = rig(
        &[striker(GAME_A), striker(GAME_B)],
        &base,
        &[archetype(
            "gong",
            &[
                "base:cooldown",
                "base:cooldown--settings",
                &format!("{GAME_A}:striker"),
                &format!("{GAME_A}:striker--public"),
                &format!("{GAME_B}:striker"),
                &format!("{GAME_B}:striker--public"),
            ],
        )],
    );
    let gong = r.spawn("gong", 1.0);
    r.ticks(2);
    let body = r.body;
    r.use_on(gong);
    let n = r.notices();
    assert!(
        n.is_empty(),
        "64 started through base-logic, no problem: {n:#?}"
    );
    assert_eq!(running_of(&mut r, body, GAME_A), 32);
    assert_eq!(running_of(&mut r, body, GAME_B), 32);
    assert_eq!(
        running_of(&mut r, body, "base-logic"),
        0,
        "none base-logic's"
    );
    assert!(holds(&mut r, body, &format!("{GAME_A}:g0")));
    r.use_on(gong);
    // Both refusals are base-logic's one problem (same entry and line), the second its
    // repeat; each game's run is undone and neither game holds a 33rd.
    let problems = r.problems();
    eprintln!(
        "{:#?}",
        problems.iter().map(|p| p.notice()).collect::<Vec<_>>()
    );
    assert_eq!(problems.len(), 1, "{problems:#?}");
    assert!(problems[0].notice().contains("g32"), "{problems:#?}");
    assert_eq!(times(&mut r, problems[0].id), 2, "each game's 33rd refused");
    assert_eq!(r.ints(gong, &format!("{GAME_A}:striker--public")), [1]);
    assert_eq!(r.ints(gong, &format!("{GAME_B}:striker--public")), [1]);
    assert_eq!(running_of(&mut r, body, GAME_A), 32);
    assert_eq!(running_of(&mut r, body, GAME_B), 32);
    r.server.shutdown().unwrap();
}
