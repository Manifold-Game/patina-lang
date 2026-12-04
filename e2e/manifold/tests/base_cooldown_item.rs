//! O6 (the owner's decision, 2026-12-04): an item's id (`item.id`) passed to base's
//! `Cooldown` (`per: .item`), a cooldown kept for each item. A game's wand, one of a
//! kind, casts on a predicted press if its holder's Cooldown says that wand is ready,
//! and starts it, for that wand alone:
//!
//! - ada holds two wands of the one kind: one press casts both, since each keeps its
//!   own time (a time per player would let only the first cast), and a second press
//!   casts neither;
//! - a wand moved to another slot of ada's bag keeps its id, so its time holds it;
//! - handed to bo, the wand is the same item (its id unchanged): its time is kept per
//!   holder (items-1 R5, as `item.cooldown_ready` keeps an item's own), so it casts for
//!   bo, and handed back to ada within her time, it does not cast for her.
//!
//! A game can't write an enum setting in data yet, so this test builds a copy of
//! base-logic whose `per` starts at `.item`, as `base_logic`'s `.everyone` test does.

mod support;

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, base_pack_req, base_packs, home, player_pack, repo, write};

const GAME: &str = "patina-e2e-wands";
const PLAYERS: &str = "patina-e2e-wands-players";
const WAND: &str = "patina-e2e-wands:wand";
const CAST: &str = "patina-e2e-wands:cast";

/// The wand: a cast is a predicted press, counted on the stack (`casts`), when the
/// holder's Cooldown says this wand is ready; it starts the wand's time, 30 s.
const WAND_PTA: &str = "item Wand: Carried {
    sync var casts = 0

    predicted on press(@patina-e2e-wands:cast) {
        if holder.Cooldown.ready_for(holder, item: item.id) {
            holder.Cooldown.start_for(holder, for: 30s, item: item.id)
            casts += 1
        }
    }
}
";

/// Each wand in `body`'s bag: its uid and its casts, in slot order.
fn wands(server: &mut Server, body: u64) -> Vec<(u64, i64)> {
    server
        .with_world(move |world| {
            let e = manifold_ecs::Entity::from_bits(body).expect("a body").0;
            let hecs = world.hecs_ref();
            let c = hecs
                .get::<&manifold_item::container::HostContainer>(e)
                .expect("the body's bag");
            let mut out = Vec::new();
            for section in &c.0.sections {
                if let manifold_item::container::SectionDataWire::Slots(slots) = &section.data {
                    for (_, st) in slots {
                        if st.kind != WAND {
                            continue;
                        }
                        let casts = st
                            .patch
                            .set
                            .iter()
                            .find(|(k, _, _)| k == "patina-e2e-wands:wand--public")
                            .map_or(0, |(_, _, v)| support::ints(v)[0]);
                        out.push((st.uid.expect("a unique wand"), casts));
                    }
                }
            }
            out
        })
        .unwrap()
}

/// The casts of the wand whose uid is `uid`, in `body`'s bag.
fn casts(server: &mut Server, body: u64, uid: u64) -> Option<i64> {
    wands(server, body)
        .into_iter()
        .find(|(u, _)| *u == uid)
        .map(|(_, c)| c)
}

/// The slot index of the wand `uid` in `body`'s bag.
fn slot_of(server: &mut Server, body: u64, uid: u64) -> u32 {
    server
        .with_world(move |world| {
            let e = manifold_ecs::Entity::from_bits(body).expect("a body").0;
            let hecs = world.hecs_ref();
            let c = hecs
                .get::<&manifold_item::container::HostContainer>(e)
                .expect("the body's bag");
            for section in &c.0.sections {
                if let manifold_item::container::SectionDataWire::Slots(slots) = &section.data {
                    for (i, st) in slots {
                        if st.uid == Some(uid) {
                            return *i;
                        }
                    }
                }
            }
            panic!("no wand {uid} in that bag")
        })
        .unwrap()
}

/// Move the stack in slot `from_index` of `from`'s bag to slot `to_index` of `to`'s, by
/// the server's own rule.
fn move_stack(server: &mut Server, from: u64, from_index: u32, to: u64, to_index: u32) {
    use manifold_item::api::{ContainerRef, HostRef, ItemOp, SlotRef};
    use manifold_item::ops::Count;
    use manifold_server_state::items::{ItemActor, ItemOrigin, ItemTxn, submit_item_txn};
    server
        .with_world(move |world| {
            let id = |b: u64| {
                manifold_engine::entity_identity::durable_id(
                    world,
                    manifold_ecs::Entity::from_bits(b).expect("a body"),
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

/// A cast by `who`: pressed for one input tick, let go at the next, and a quarter
/// second more, every player's machine stepping (the server has answered).
fn cast(server: &mut Server, pressers: &mut [&mut Presser], who: usize, rate: u32) {
    pressers[who].press(CAST).unwrap();
    server.step_with_pressers(&mut [], pressers, 1).unwrap();
    server
        .step_with_pressers(&mut [], pressers, rate / 4)
        .unwrap();
}

#[test]
fn a_cooldown_per_item_keeps_each_items_time_by_its_id() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    // base-logic, `per` starting at `.item`, built here; the packs it needs as they are.
    let mut base = base_packs(&["base-logic"]);
    let logic = tmp.path().join("base-logic");
    support::copy_tree(
        base.iter().find(|d| d.ends_with("base-logic")).unwrap(),
        &logic,
    );
    let script = logic.join("scripts/cooldown.pta");
    let text = std::fs::read_to_string(&script).unwrap();
    let per_item = text.replace("let per = CooldownPer.player", "let per = CooldownPer.item");
    assert_ne!(text, per_item);
    std::fs::write(&script, per_item).unwrap();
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
    write(&game, "scripts/wand.pta", WAND_PTA);
    write(
        &game,
        "data/items/wand.ron",
        &format!("ItemKind(id: \"{WAND}\", components: {{ \"manifold:identity\": Unique }})\n"),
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
        .expect("the wand builds against base-logic");

    // The players' body carries a bag (one list section, the owner's) and base's
    // Cooldown.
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
    let (ada_body, bo_body) = (ada_body.expect("ada's body"), bo_body.expect("bo's body"));
    server
        .step_with_pressers(&mut [], &mut [&mut ada, &mut bo], 20)
        .unwrap();
    for _ in 0..2 {
        server
            .with_world(|world| manifold_server_state::items::probe::give(world, "ada", WAND, 1))
            .unwrap()
            .expect("a wand for ada");
    }
    server
        .step_with_pressers(&mut [], &mut [&mut ada, &mut bo], 20)
        .unwrap();
    let held = wands(&mut server, ada_body);
    assert_eq!(held.len(), 2, "two wands, one of a kind each: {held:?}");
    let (first, second) = (held[0].0, held[1].0);
    let rate = support::tick_rate(&mut server);

    // One press: each wand is ready for itself, so both cast.
    cast(&mut server, &mut [&mut ada, &mut bo], 0, rate);
    assert_eq!(
        casts(&mut server, ada_body, first),
        Some(1),
        "the first wand"
    );
    assert_eq!(
        casts(&mut server, ada_body, second),
        Some(1),
        "the second wand"
    );
    // Within their times, neither casts.
    cast(&mut server, &mut [&mut ada, &mut bo], 0, rate);
    assert_eq!(
        wands(&mut server, ada_body),
        vec![(first, 1), (second, 1)],
        "both hold"
    );

    // The first wand to another slot of ada's bag: the same item, its time still on.
    let from = slot_of(&mut server, ada_body, first);
    move_stack(&mut server, ada_body, from, ada_body, 8);
    server
        .step_with_pressers(&mut [], &mut [&mut ada, &mut bo], 4)
        .unwrap();
    assert_eq!(slot_of(&mut server, ada_body, first), 8, "it moved");
    cast(&mut server, &mut [&mut ada, &mut bo], 0, rate);
    assert_eq!(
        casts(&mut server, ada_body, first),
        Some(1),
        "its time held it in its new slot"
    );

    // Handed to bo: his time for it is his own, so it casts for him.
    move_stack(&mut server, ada_body, 8, bo_body, 0);
    server
        .step_with_pressers(&mut [], &mut [&mut ada, &mut bo], 20)
        .unwrap();
    assert_eq!(casts(&mut server, bo_body, first), Some(1), "bo has it");
    cast(&mut server, &mut [&mut ada, &mut bo], 1, rate);
    assert_eq!(
        casts(&mut server, bo_body, first),
        Some(2),
        "it cast for bo"
    );

    // Back to ada within her time for it: the same id finds her time, so it holds.
    move_stack(&mut server, bo_body, 0, ada_body, 8);
    server
        .step_with_pressers(&mut [], &mut [&mut ada, &mut bo], 20)
        .unwrap();
    cast(&mut server, &mut [&mut ada, &mut bo], 0, rate);
    assert_eq!(
        wands(&mut server, ada_body)
            .into_iter()
            .filter(|(u, _)| *u == first || *u == second)
            .collect::<Vec<_>>()
            .len(),
        2
    );
    assert_eq!(
        casts(&mut server, ada_body, first),
        Some(2),
        "her time for this wand still holds it"
    );
    assert_eq!(
        casts(&mut server, ada_body, second),
        Some(1),
        "and the other"
    );

    for (who, p) in [("ada", &ada), ("bo", &bo)] {
        assert!(
            p.divergences().is_empty(),
            "{who}'s machine ran each press as the server did: {:?}",
            p.divergences()
        );
    }
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}
