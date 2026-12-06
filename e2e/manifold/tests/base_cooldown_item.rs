//! O6, the owner's decision of 2026-12-04: base's `Cooldown` with `per: .item` keeps
//! the time on the item. The engine keeps each item's ready-again tick on its stack
//! (`manifold:cooldowns`), in server ticks, so the time runs down wherever the item is
//! and follows it to its next holder; a merged stack keeps the longer time. The holder's
//! machine still predicts the press: while the item is active on a body, the engine
//! gives that body the item's time.
//!
//! A game's wand (one of a kind) and charm (stackable) cast on a predicted press when
//! their holder's Cooldown says that item is ready, and start its time, 10 s:
//!
//! - ada holds two wands of the one kind: one press casts both (each keeps its own
//!   time), and a second press casts neither;
//! - the first wand, handed to bo within its time, does not cast for him: its time came
//!   with it;
//! - the second wand, put in a chest within its time and taken out to bo halfway, still
//!   holds; at the end of its time, counted from its cast (not frozen in the chest), it
//!   casts for bo, as the first does;
//! - a charm cast by bo, merged onto one ada cast earlier, keeps bo's (the longer)
//!   time: past ada's time the merged stack still holds, and casts past bo's;
//! - with the default, `per: .player`, a player's two wands share one time.
//!
//! A game can't write an enum setting in data yet, so the first test builds a copy of
//! base-logic whose `per` starts at `.item`, as `base_logic`'s `.everyone` test does.

mod support;

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, base_pack_req, base_packs, home, player_pack, repo, write};

const GAME: &str = "patina-e2e-wands";
const PLAYERS: &str = "patina-e2e-wands-players";
const WAND: &str = "patina-e2e-wands:wand";
const CHARM: &str = "patina-e2e-wands:charm";
const CAST: &str = "patina-e2e-wands:cast";
/// The items' time, in seconds.
const TIME: u64 = 10;

/// A cast is a predicted press, counted on the stack (`casts`), when the holder's
/// Cooldown says this item is ready; it starts the item's time.
fn item_pta(name: &str) -> String {
    format!(
        "item {name}: Carried {{
    sync var casts = 0

    predicted on press(@patina-e2e-wands:cast) {{
        if holder.Cooldown.ready_for(holder, item: item.id) {{
            holder.Cooldown.start_for(holder, for: {TIME}s, item: item.id)
            casts += 1
        }}
    }}
}}
"
    )
}

/// The stacks of `kind` in `entity`'s container: (slot, uid, count, casts), in slot
/// order.
fn stacks(
    server: &mut Server,
    entity: u64,
    kind: &'static str,
) -> Vec<(u32, Option<u64>, u32, i64)> {
    server
        .with_world(move |world| {
            let e = manifold_ecs::Entity::from_bits(entity)
                .expect("an entity")
                .0;
            let hecs = world.hecs_ref();
            let c = hecs
                .get::<&manifold_item::container::HostContainer>(e)
                .expect("a container");
            let public = format!("{kind}--public");
            let mut out = Vec::new();
            for section in &c.0.sections {
                if let manifold_item::container::SectionDataWire::Slots(slots) = &section.data {
                    for (i, st) in slots {
                        if st.kind != kind {
                            continue;
                        }
                        let casts = st
                            .patch
                            .set
                            .iter()
                            .find(|(k, _, _)| *k == public)
                            .map_or(0, |(_, _, v)| support::ints(v)[0]);
                        out.push((*i, st.uid, st.count, casts));
                    }
                }
            }
            out
        })
        .unwrap()
}

/// The casts of the wand `uid` in `entity`'s container.
fn casts(server: &mut Server, entity: u64, uid: u64) -> Option<i64> {
    stacks(server, entity, WAND)
        .into_iter()
        .find(|s| s.1 == Some(uid))
        .map(|s| s.3)
}

/// The slot of the wand `uid` in `entity`'s container.
fn slot_of(server: &mut Server, entity: u64, uid: u64) -> u32 {
    stacks(server, entity, WAND)
        .into_iter()
        .find(|s| s.1 == Some(uid))
        .unwrap_or_else(|| panic!("no wand {uid} there"))
        .0
}

/// Move the stack in slot `from_index` of `from`'s container to slot `to_index` of
/// `to`'s (merging if `to_index` holds one it merges with), by the server's own rule.
fn move_stack(server: &mut Server, from: u64, from_index: u32, to: u64, to_index: u32) {
    use manifold_item::api::{ContainerRef, HostRef, ItemOp, SlotRef};
    use manifold_item::ops::Count;
    use manifold_server_state::items::{ItemActor, ItemOrigin, ItemTxn, submit_item_txn};
    server
        .with_world(move |world| {
            let id = |b: u64| {
                manifold_engine::entity_identity::durable_id(
                    world,
                    manifold_ecs::Entity::from_bits(b).expect("an entity"),
                )
            };
            let (a, b) = (id(from), id(to));
            submit_item_txn(
                world,
                ItemTxn {
                    actor: ItemActor::Rule(None),
                    ops: vec![ItemOp::Move {
                        from: SlotRef::index(ContainerRef::root(HostRef::Entity(a)), 0, from_index),
                        to: SlotRef::index(ContainerRef::root(HostRef::Entity(b)), 0, to_index),
                        count: Count::All,
                        guard: None,
                    }],
                    key: None,
                    space: manifold_world::WorldSpaceId::DEFAULT,
                    peer: None,
                    origin: ItemOrigin::System("O6 e2e"),
                },
            )
            .map(|_| ())
        })
        .unwrap()
        .expect("the move is submitted");
}

/// The server tick.
fn now(server: &mut Server) -> u64 {
    server
        .read_world(manifold_server_state::teams::current_tick)
        .unwrap()
}

/// Step every machine until the server tick is `tick`.
fn wait_until(server: &mut Server, pressers: &mut [&mut Presser], tick: u64) {
    loop {
        let at = now(server);
        if at >= tick {
            return;
        }
        let n = u32::try_from((tick - at).min(10)).unwrap();
        server.step_with_pressers(&mut [], pressers, n).unwrap();
    }
}

/// A cast by `who`: pressed for one input tick, let go at the next, and a quarter
/// second more, every player's machine stepping (the server has answered).
fn cast(server: &mut Server, pressers: &mut [&mut Presser], who: usize, rate: u32) {
    pressers[who].press(CAST).unwrap();
    server.step_with_pressers(&mut [], pressers, 1).unwrap();
    server
        .step_with_pressers(&mut [], pressers, rate / 4)
        .unwrap();
}

/// A running session of the wands game: the server, its players' pressers and bodies.
struct Rig {
    server: Server,
    ada: Presser,
    bo: Presser,
    ada_body: u64,
    bo_body: u64,
    rate: u32,
    _tmp: tempfile::TempDir,
}

impl Rig {
    /// Step every machine `n` ticks.
    fn step(&mut self, n: u32) {
        self.server
            .step_with_pressers(&mut [], &mut [&mut self.ada, &mut self.bo], n)
            .unwrap();
    }

    /// A cast by ada (0) or bo (1).
    fn cast(&mut self, who: usize) {
        let rate = self.rate;
        cast(
            &mut self.server,
            &mut [&mut self.ada, &mut self.bo],
            who,
            rate,
        );
    }

    /// Step until the server tick is `tick`.
    fn wait_until(&mut self, tick: u64) {
        wait_until(&mut self.server, &mut [&mut self.ada, &mut self.bo], tick);
    }

    /// Give the player named `who` `count` of `kind`.
    fn give(&mut self, who: &'static str, kind: &'static str, count: u32) {
        self.server
            .with_world(move |world| {
                manifold_server_state::items::probe::give(world, who, kind, count)
            })
            .unwrap()
            .unwrap_or_else(|e| panic!("{kind} for {who}: {e}"));
        self.step(20);
    }

    /// No divergence on either machine, no problem on the server; shut down.
    fn finish(mut self) {
        for (who, p) in [("ada", &self.ada), ("bo", &self.bo)] {
            assert!(
                p.divergences().is_empty(),
                "{who}'s machine ran each press as the server did: {:?}",
                p.divergences()
            );
        }
        let problems = support::notices(&mut self.server);
        assert!(problems.is_empty(), "no problem: {problems:#?}");
        self.server.shutdown().unwrap();
    }
}

/// The wands game on base-logic, `per` starting at `.item` if `per_item` (built here,
/// from the checkout's), else as it is; ada and bo joined, each with a bag and base's
/// Cooldown; a chest archetype with a bag.
fn rig(per_item: bool) -> Rig {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let mut base = base_packs(&["base-logic"]);
    if per_item {
        let logic = tmp.path().join("base-logic");
        support::copy_tree(
            base.iter().find(|d| d.ends_with("base-logic")).unwrap(),
            &logic,
        );
        let script = logic.join("scripts/cooldown.pta");
        let text = std::fs::read_to_string(&script).unwrap();
        let per = text.replace("let per = CooldownPer.player", "let per = CooldownPer.item");
        assert_ne!(text, per);
        std::fs::write(&script, per).unwrap();
        let needs: Vec<std::path::PathBuf> = base
            .iter()
            .filter(|d| !d.ends_with("base-logic"))
            .cloned()
            .collect();
        Session::open(&logic, &needs)
            .build()
            .expect("base-logic builds with `per: .item`");
        for d in base.iter_mut().filter(|d| d.ends_with("base-logic")) {
            *d = logic.clone();
        }
    }

    let game = tmp.path().join(GAME);
    let logic_req = base_pack_req("base-logic");
    write(
        &game,
        "mod.toml",
        &format!(
            "[package]
id = \"{GAME}\"
name = \"{GAME}\"
display_name = \"{GAME}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"wands.component.wasm\"
data_format = 1

[deps]
base-logic = \"{logic_req}\"

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(&game, "scripts/wand.pta", &item_pta("Wand"));
    write(&game, "scripts/charm.pta", &item_pta("Charm"));
    write(
        &game,
        "data/items/wand.ron",
        &format!("ItemKind(id: \"{WAND}\", components: {{ \"manifold:identity\": Unique }})\n"),
    );
    write(
        &game,
        "data/items/charm.ron",
        &format!("ItemKind(id: \"{CHARM}\", components: {{ \"manifold:max_stack\": 16 }})\n"),
    );
    write(
        &game,
        "data/declarations/actions.ron",
        &format!(
            r#"[
    (
        key: "{CAST}",
        kind: Button,
        scope: Simulation,
        contexts: [],
        defaults: [(slot: KBM0, binding_ron: "Key(KeyR)", host: Any)],
        category: Some("interaction"),
        order: 20,
        sampling: State,
        accumulation: None,
        consume: true,
        a11y: (toggle: false, repeat_to_hold: None),
        remappable: true,
        shares_with: [],
        command: None,
        processors_ron: [],
    ),
]
"#
        ),
    );
    Session::open(&game, &base)
        .build()
        .expect("the wands build against base-logic");

    // The players' body carries a bag (one list section, the owner's) and base's
    // Cooldown; a chest is a thing with the same bag.
    let players = tmp.path().join(PLAYERS);
    player_pack(
        &players,
        PLAYERS,
        &[
            &format!("\"manifold-item:container\": (layout: \"{PLAYERS}:bag\")"),
            "base:cooldown",
            "base:cooldown--settings",
        ],
        true,
    );
    write(
        &players,
        "data/container_layouts/bag.ron",
        &format!(
            r#"ContainerLayout(
    id: "{PLAYERS}:bag",
    hosts: [Entity],
    audience: Owner,
    acl: Entries([(principal: Owner, allow: [View, Deposit, Withdraw, Manage])]),
    sections: [ Section(name: "bag", topology: List(9)) ],
)
"#
        ),
    );
    write(
        &players,
        "data/archetypes/chest.ron",
        &format!(
            r#"Archetype(id: "{PLAYERS}:chest", persistence: Saved,
    components: {{
        "manifold-sim:position": (),
        "manifold-item:container": (layout: "{PLAYERS}:bag"),
    }})
"#
        ),
    );

    let mut test = ModTest::at(&game);
    for dir in &base {
        test = test.with_dev_mod(dir);
    }
    let booted = test
        .with_dev_mod(repo().join("tests/mods/test-patina"))
        .with_dev_mod(&players)
        .boot()
        .expect("the wands and base-logic boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PLAYERS}:floor")),
        )
        .expect("a development session");
    let mut ada = server
        .join_presser("ada", PresserOptions::default())
        .expect("ada joins");
    let mut bo = server
        .join_presser("bo", PresserOptions::default())
        .expect("bo joins");
    let (mut ada_body, mut bo_body) = (None, None);
    for _ in 0..400 {
        ada_body = ada_body.or_else(|| {
            ada.player_id()
                .and_then(|p| support::body_of(&mut server, p))
        });
        bo_body = bo_body.or_else(|| {
            bo.player_id()
                .and_then(|p| support::body_of(&mut server, p))
        });
        if ada_body.is_some() && bo_body.is_some() {
            break;
        }
        server
            .step_with_pressers(&mut [], &mut [&mut ada, &mut bo], 1)
            .unwrap();
    }
    let rate = support::tick_rate(&mut server);
    let mut rig = Rig {
        server,
        ada,
        bo,
        ada_body: ada_body.expect("ada's body"),
        bo_body: bo_body.expect("bo's body"),
        rate,
        _tmp: tmp,
    };
    rig.step(20);
    rig
}

#[test]
fn an_items_own_time_follows_it_runs_down_anywhere_and_survives_a_merge() {
    let mut r = rig(true);
    let (ada, bo) = (r.ada_body, r.bo_body);
    let second = u64::from(r.rate);
    let chest = support::spawn(
        &mut r.server,
        &format!("{PLAYERS}:chest"),
        glam::Vec3::new(2.0, 1.0, 0.0),
    );
    r.give("ada", WAND, 1);
    r.give("ada", WAND, 1);
    let held = stacks(&mut r.server, ada, WAND);
    assert_eq!(held.len(), 2, "two wands, one of a kind each: {held:?}");
    let (first, other) = (held[0].1.unwrap(), held[1].1.unwrap());

    // Two of a kind, each with its own time: one press casts both.
    let t0 = now(&mut r.server);
    r.cast(0);
    assert_eq!(casts(&mut r.server, ada, first), Some(1), "the first wand");
    assert_eq!(casts(&mut r.server, ada, other), Some(1), "the second wand");
    // Within their times, neither casts.
    r.cast(0);
    assert_eq!(casts(&mut r.server, ada, first), Some(1), "the first holds");
    assert_eq!(
        casts(&mut r.server, ada, other),
        Some(1),
        "the second holds"
    );

    // The second wand into the chest, within its time.
    let from = slot_of(&mut r.server, ada, other);
    move_stack(&mut r.server, ada, from, chest, 0);
    r.step(4);
    assert_eq!(
        stacks(&mut r.server, chest, WAND).len(),
        1,
        "the chest has it"
    );

    // The first handed to bo, within its time: its time came with it.
    let from = slot_of(&mut r.server, ada, first);
    move_stack(&mut r.server, ada, from, bo, 0);
    r.step(20);
    assert_eq!(casts(&mut r.server, bo, first), Some(1), "bo has it");
    r.cast(1);
    assert_eq!(
        casts(&mut r.server, bo, first),
        Some(1),
        "the wand's running time holds it for bo, who never used it"
    );

    // Halfway, the second out of the chest to bo: it still holds.
    r.wait_until(t0 + TIME * second / 2);
    move_stack(&mut r.server, chest, 0, bo, 1);
    r.step(20);
    r.cast(1);
    assert_eq!(
        casts(&mut r.server, bo, other),
        Some(1),
        "its time held in the chest"
    );
    assert_eq!(casts(&mut r.server, bo, first), Some(1));

    // At the end of their time from the cast, both cast for bo: the chest did not stop
    // the second's clock (stopped, it would have most of half its time left).
    r.wait_until(t0 + TIME * second + second / 2);
    r.cast(1);
    assert_eq!(
        casts(&mut r.server, bo, first),
        Some(2),
        "the first, its time over"
    );
    assert_eq!(
        casts(&mut r.server, bo, other),
        Some(2),
        "the second, its time over though half of it was in a chest"
    );

    // A merge keeps the longer time. ada casts a charm, which goes into the chest;
    // later bo casts one of his own and it is merged onto ada's.
    r.give("ada", CHARM, 1);
    let ta = now(&mut r.server);
    r.cast(0);
    let charms = stacks(&mut r.server, ada, CHARM);
    assert_eq!(charms.len(), 1);
    assert_eq!(charms[0].3, 1, "ada's charm cast");
    move_stack(&mut r.server, ada, charms[0].0, chest, 0);
    r.step(4);
    r.wait_until(ta + 4 * second);
    r.give("bo", CHARM, 1);
    let tb = now(&mut r.server);
    r.cast(1);
    let charms = stacks(&mut r.server, bo, CHARM);
    assert_eq!(charms.len(), 1);
    assert_eq!(charms[0].3, 1, "bo's charm cast");
    move_stack(&mut r.server, bo, charms[0].0, chest, 0);
    r.step(4);
    let merged = stacks(&mut r.server, chest, CHARM);
    assert_eq!(merged.len(), 1, "one stack: {merged:?}");
    assert_eq!(merged[0].2, 2, "the two merged");
    assert!(stacks(&mut r.server, bo, CHARM).is_empty());

    // Past ada's time, not bo's: the merged stack, out to ada, still holds.
    r.wait_until(ta + TIME * second + second / 2);
    assert!(now(&mut r.server) + second < tb + TIME * second);
    move_stack(&mut r.server, chest, 0, ada, 5);
    r.step(20);
    r.cast(0);
    let charms = stacks(&mut r.server, ada, CHARM);
    assert_eq!(
        charms.iter().map(|s| (s.2, s.3)).collect::<Vec<_>>(),
        vec![(2, 1)],
        "the merged stack keeps the longer time"
    );
    // Past bo's: it casts.
    r.wait_until(tb + TIME * second + second / 2);
    r.cast(0);
    assert_eq!(
        stacks(&mut r.server, ada, CHARM)[0].3,
        2,
        "its time over, it casts"
    );
    r.finish();
}

#[test]
fn a_cooldown_per_player_is_shared_by_a_players_items() {
    let mut r = rig(false);
    let ada = r.ada_body;
    r.give("ada", WAND, 1);
    r.give("ada", WAND, 1);
    let held = stacks(&mut r.server, ada, WAND);
    assert_eq!(held.len(), 2, "{held:?}");
    // `per: .player`, the default: the wands' `item:` changes nothing, and one press
    // casts one of them; the other shares its time.
    r.cast(0);
    let after: Vec<i64> = stacks(&mut r.server, ada, WAND)
        .iter()
        .map(|s| s.3)
        .collect();
    assert_eq!(
        after.iter().sum::<i64>(),
        1,
        "one cast between them: {after:?}"
    );
    r.cast(0);
    let again: Vec<i64> = stacks(&mut r.server, ada, WAND)
        .iter()
        .map(|s| s.3)
        .collect();
    assert_eq!(again, after, "within ada's time, neither");
    // Past it, one again.
    let second = u64::from(r.rate);
    let t = now(&mut r.server);
    r.wait_until(t + TIME * second + second / 2);
    r.cast(0);
    let last: Vec<i64> = stacks(&mut r.server, ada, WAND)
        .iter()
        .map(|s| s.3)
        .collect();
    assert_eq!(last.iter().sum::<i64>(), 2, "{last:?}");
    r.finish();
}
