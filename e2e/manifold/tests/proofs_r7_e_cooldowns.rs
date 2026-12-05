//! Two parts of a cooldown per item (O6, the owner's decision of 2026-12-04) only a
//! running engine shows (decision-proofs, unit r7/proofs-4): base's `Cooldown`, its
//! time kept on the item with `per: .item`, as `base_cooldown_item.rs` builds it.
//!
//! - `a_split_gives_both_halves_the_same_ready_again_tick`: a stack of two charms
//!   casts (its time starts on the stack), and one charm is split off into a chest.
//!   Both halves keep the same ready-again tick in their `manifold:cooldowns`; the half
//!   left with ada and the half handed from the chest to bo both hold within the time,
//!   and both cast at its end.
//! - `per_item_naming_no_item_counts_as_per_player`: with `per: .item`, an item whose
//!   press names no item (`ready_for(holder)`, `start_for(holder, for: 10s)`) keeps
//!   its time on its holder, as `.player` does: ada's two plain items share one time,
//!   neither stack keeps a cooldown of its own, one handed to bo casts for him at
//!   once (the time stayed with ada), and a wand that names its item still casts in
//!   ada's time (its own).

mod support;

use manifold_item::ops::Count;
use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, base_pack_req, base_packs, home, player_pack, repo, write};

const GAME: &str = "patina-r7-e-wands";
const PLAYERS: &str = "patina-r7-e-wands-players";
const WAND: &str = "patina-r7-e-wands:wand";
const CHARM: &str = "patina-r7-e-wands:charm";
const PLAIN: &str = "patina-r7-e-wands:plain";
const CAST: &str = "patina-r7-e-wands:cast";
/// The items' time, in seconds.
const TIME: u64 = 10;

/// A cast is a predicted press, counted on the stack (`casts`), when the holder's
/// Cooldown says this item is ready; it starts the item's time.
fn item_pta(name: &str) -> String {
    format!(
        "item {name}: Carried {{
    sync var casts = 0

    predicted on press(@patina-r7-e-wands:cast) {{
        if holder.Cooldown.ready_for(holder, item: item.id) {{
            holder.Cooldown.start_for(holder, for: {TIME}s, item: item.id)
            casts += 1
        }}
    }}
}}
"
    )
}

/// An item whose cast names no item: with `per: .item` its time is its holder's.
const PLAIN_PTA: &str = "item Plain: Carried {
    sync var casts = 0

    predicted on press(@patina-r7-e-wands:cast) {
        if holder.Cooldown.ready_for(holder) {
            holder.Cooldown.start_for(holder, for: 10s)
            casts += 1
        }
    }
}
";

/// The `manifold:cooldowns` of each stack of `kind` in `entity`'s container: (slot,
/// each key's ready-again tick), in slot order.
fn cooldowns(
    server: &mut Server,
    entity: u64,
    kind: &'static str,
) -> Vec<(u32, Vec<(String, u64)>)> {
    server
        .with_world(move |world| {
            let e = manifold_ecs::Entity::from_bits(entity)
                .expect("an entity")
                .0;
            let hecs = world.hecs_ref();
            let c = hecs
                .get::<&manifold_item::container::HostContainer>(e)
                .expect("a container");
            let mut out = Vec::new();
            for section in &c.0.sections {
                if let manifold_item::container::SectionDataWire::Slots(slots) = &section.data {
                    for (i, st) in slots {
                        if st.kind != kind {
                            continue;
                        }
                        let kept = st
                            .patch
                            .set
                            .iter()
                            .find(|(k, _, _)| k == "manifold:cooldowns")
                            .map(|(_, _, v)| {
                                postcard::from_bytes::<manifold_item::cooldowns::ItemCooldowns>(v)
                                    .expect("a stack's cooldowns")
                                    .entries
                                    .into_iter()
                                    .map(|c| (c.key, c.ready_at))
                                    .collect()
                            })
                            .unwrap_or_default();
                        out.push((*i, kept));
                    }
                }
            }
            out
        })
        .unwrap()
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
fn move_stack(
    server: &mut Server,
    from: u64,
    from_index: u32,
    to: u64,
    to_index: u32,
    count: manifold_item::ops::Count,
) {
    use manifold_item::api::{ContainerRef, HostRef, ItemOp, SlotRef};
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
                        count,
                        guard: None,
                    }],
                    key: None,
                    space: manifold_world::WorldSpaceId::DEFAULT,
                    peer: None,
                    origin: ItemOrigin::System("r7 proofs e2e"),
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
    write(&game, "scripts/plain.pta", PLAIN_PTA);
    write(
        &game,
        "data/items/wand.ron",
        &format!("ItemKind(id: \"{WAND}\", components: {{ \"manifold:identity\": Unique }})\n"),
    );
    write(
        &game,
        "data/items/plain.ron",
        &format!(
            "ItemKind(id: \"{PLAIN}\", components: {{ \"manifold:identity\": Unique }})
"
        ),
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
fn a_split_gives_both_halves_the_same_ready_again_tick() {
    let mut r = rig(true);
    let (ada, bo) = (r.ada_body, r.bo_body);
    let second = u64::from(r.rate);
    let chest = support::spawn(
        &mut r.server,
        &format!("{PLAYERS}:chest"),
        glam::Vec3::new(2.0, 1.0, 0.0),
    );
    r.give("ada", CHARM, 2);
    let held = stacks(&mut r.server, ada, CHARM);
    assert_eq!(held.len(), 1, "one stack of two: {held:?}");
    assert_eq!(held[0].2, 2);

    // The stack casts once, its time starting on it.
    let t0 = now(&mut r.server);
    r.cast(0);
    let held = stacks(&mut r.server, ada, CHARM);
    assert_eq!((held[0].2, held[0].3), (2, 1), "the stack cast once");
    let before = cooldowns(&mut r.server, ada, CHARM);
    assert_eq!(before.len(), 1, "{before:?}");
    assert_eq!(
        before[0].1.len(),
        1,
        "one key kept on the stack: {before:?}"
    );
    let ready = before[0].1[0].1;
    assert!(ready > now(&mut r.server), "still running: {ready}");

    // One charm split off into the chest: both halves keep the same tick.
    move_stack(&mut r.server, ada, held[0].0, chest, 0, Count::One);
    r.step(4);
    let mine = cooldowns(&mut r.server, ada, CHARM);
    let theirs = cooldowns(&mut r.server, chest, CHARM);
    assert_eq!(
        stacks(&mut r.server, ada, CHARM)
            .iter()
            .map(|s| s.2)
            .collect::<Vec<_>>(),
        vec![1],
        "one left with ada"
    );
    assert_eq!(
        stacks(&mut r.server, chest, CHARM)
            .iter()
            .map(|s| s.2)
            .collect::<Vec<_>>(),
        vec![1],
        "one in the chest"
    );
    assert_eq!(mine.len(), 1);
    assert_eq!(theirs.len(), 1);
    assert_eq!(mine[0].1, before[0].1, "ada's half keeps the stack's tick");
    assert_eq!(theirs[0].1, before[0].1, "the chest's half, the same tick");

    // Within the time, neither half casts: ada's, and the chest's handed to bo.
    r.cast(0);
    assert_eq!(
        stacks(&mut r.server, ada, CHARM)[0].3,
        1,
        "ada's half holds"
    );
    move_stack(&mut r.server, chest, 0, bo, 0, Count::All);
    r.step(20);
    r.cast(1);
    assert_eq!(
        stacks(&mut r.server, bo, CHARM)[0].3,
        1,
        "bo's half holds: the split gave it the stack's time"
    );

    // At the end of the time, both cast.
    r.wait_until(t0 + TIME * second + second / 2);
    r.cast(0);
    r.cast(1);
    assert_eq!(
        stacks(&mut r.server, ada, CHARM)[0].3,
        2,
        "ada's half casts"
    );
    assert_eq!(stacks(&mut r.server, bo, CHARM)[0].3, 2, "bo's half casts");
    r.finish();
}

#[test]
fn per_item_naming_no_item_counts_as_per_player() {
    let mut r = rig(true);
    let (ada, bo) = (r.ada_body, r.bo_body);
    r.give("ada", PLAIN, 1);
    r.give("ada", PLAIN, 1);
    let held = stacks(&mut r.server, ada, PLAIN);
    assert_eq!(
        held.len(),
        2,
        "two plain items, one of a kind each: {held:?}"
    );

    // One press: one of the two casts; the other shares its holder's time.
    r.cast(0);
    let after: Vec<(Option<u64>, i64)> = stacks(&mut r.server, ada, PLAIN)
        .iter()
        .map(|s| (s.1, s.3))
        .collect();
    assert_eq!(
        after.iter().map(|s| s.1).sum::<i64>(),
        1,
        "one cast between them, as `.player`: {after:?}"
    );
    // Neither stack keeps a time of its own: it is the holder's.
    for (slot, kept) in cooldowns(&mut r.server, ada, PLAIN) {
        assert!(kept.is_empty(), "slot {slot} keeps {kept:?}");
    }
    r.cast(0);
    let again: Vec<(Option<u64>, i64)> = stacks(&mut r.server, ada, PLAIN)
        .iter()
        .map(|s| (s.1, s.3))
        .collect();
    assert_eq!(again, after, "within ada's time, neither");

    // A wand names its item: its time is its own, so it casts in ada's.
    r.give("ada", WAND, 1);
    r.cast(0);
    let wands = stacks(&mut r.server, ada, WAND);
    assert_eq!(wands.len(), 1);
    assert_eq!(wands[0].3, 1, "the wand casts: its time is the item's");
    let plains: i64 = stacks(&mut r.server, ada, PLAIN).iter().map(|s| s.3).sum();
    assert_eq!(plains, 1, "the plain items still hold");

    // The one that cast, handed to bo: the time stayed with ada, so it casts for him.
    let (cast, _) = after.iter().find(|s| s.1 == 1).copied().unwrap();
    let cast = cast.expect("one of a kind");
    let slot = stacks(&mut r.server, ada, PLAIN)
        .into_iter()
        .find(|s| s.1 == Some(cast))
        .unwrap()
        .0;
    move_stack(&mut r.server, ada, slot, bo, 0, Count::All);
    r.step(20);
    r.cast(1);
    let his = stacks(&mut r.server, bo, PLAIN);
    assert_eq!(his.len(), 1);
    assert_eq!(
        his[0].3, 2,
        "it casts for bo: its time was ada's, not the item's"
    );
    r.finish();
}
