//! Who hears the end of a motion an item's predicted reaction started (decisions,
//! "Input and prediction"), on the test mod `tests/mods/patina-r7-proofs-4-a` with
//! items of the test's own: two batons and a charm, each active anywhere in the
//! holder's bag (`Carried`). A baton that is charged pushes its holder east for half
//! a second on a press of `shove`; every baton and the charm count the ends of their
//! holder's motions they hear (`predicted on entity.motion.ended`).
//!
//! - `an_item_component_hears_the_end_for_its_item_alone`: the charged baton's press
//!   starts the push; at its end the charged baton hears it once, the other baton (the
//!   same item component, which did not start it) not at all, and the charm (another
//!   item component) once: on the server, and on the presser's machine alike (nothing
//!   taken back, nothing diverged).
//! - `a_motion_started_before_a_reload_is_handled_after_it_by_the_same_rule`: the same,
//!   with a save between the press and the end that changes what the end handlers add
//!   (10, not 1) and adds a handler before them (the slots move): the end runs on the
//!   new code by the same rule, on both machines.

mod proofs_r7_a_rig;
mod support;

use manifold_mod_test::Server;
use proofs_r7_a_rig::{MOD, PACK, Rig, key, rig_built};

const ITEMS: &str =
    "// Test-only (proofs_r7_a_items.rs): items that start a motion and hear its end.
struct Push: Motion {
    speed: speed

    fn step(body: Body, input: StepInput) -> Step {
        let east: Vec3 = .east
        return .keep(east * speed)
    }
}

item Baton: Carried {
    sync var charged = 0
    sync var ends = 0

    predicted on press(@patina-r7-proofs-4-a:shove) {
        if charged > 0 {
            holder.motion.start(Push(speed: 2m/s), until: .after(0.5s))
        }
    }

    predicted on entity.motion.ended {
        ends += 1
    }
}

item Charm: Carried {
    sync var ends = 0

    predicted on entity.motion.ended {
        ends += 1
    }
}
";

fn kind(name: &str) -> String {
    format!("ItemKind(id: \"{MOD}:{name}\", components: {{ \"manifold:max_stack\": 1 }})\n")
}

fn bag_layout() -> String {
    format!(
        r#"ContainerLayout(
    id: "{PACK}:bag",
    hosts: [Entity],
    audience: Owner,
    acl: Entries([(principal: Owner, allow: [View, Deposit, Withdraw, Manage])]),
    sections: [ Section(name: "bag", topology: List(9)) ],
)
"#
    )
}

fn rig() -> Rig {
    let baton = kind("baton");
    let charm = kind("charm");
    let bag = format!("\"manifold-item:container\": (layout: \"{PACK}:bag\")");
    let layout = bag_layout();
    let r = rig_built(
        &[
            ("scripts/items.pta", ITEMS),
            ("data/items/baton.ron", &baton),
            ("data/items/charm.ron", &charm),
        ],
        &[&bag],
        true,
        &[("data/container_layouts/bag.ron", &layout)],
        |dir, deps| support::Session::open(dir, deps),
    );
    r
}

/// Give the presser's player one of the mod's item `name`.
fn give(server: &mut Server, name: &str) {
    let kind = format!("{MOD}:{name}");
    server
        .with_world(move |world| {
            manifold_server_state::items::probe::give(world, "Presser", &kind, 1)
        })
        .unwrap()
        .expect("the give");
}

/// Each stack in the bag: its slot, kind and its synced part's ints.
fn stacks(server: &mut Server) -> Vec<(u32, String, Vec<i64>)> {
    server
        .read_world(|world| {
            let mut out = Vec::new();
            for (_, c) in world
                .hecs_ref()
                .query::<&manifold_item::container::HostContainer>()
                .iter()
            {
                for section in &c.0.sections {
                    if let manifold_item::container::SectionDataWire::Slots(slots) = &section.data {
                        for (slot, st) in slots {
                            let public = format!("{}--public", st.kind);
                            let ints = st
                                .patch
                                .set
                                .iter()
                                .find(|(k, _, _)| *k == public)
                                .map(|(_, _, v)| support::ints(v))
                                .unwrap_or_default();
                            out.push((*slot as u32, st.kind.clone(), ints));
                        }
                    }
                }
            }
            out.sort();
            out
        })
        .unwrap()
}

/// Charge the baton in slot `slot`: its synced part (charged, ends) set to (1, 0).
fn charge(server: &mut Server, slot: u32) {
    use manifold_item::api::{ContainerRef, HostRef, ItemOp, SlotRef};
    use manifold_server_state::items::{ItemActor, ItemOrigin, ItemRegs, ItemTxn, submit_item_txn};
    server
        .with_world(move |world| {
            let regs = std::sync::Arc::clone(&world.resource::<ItemRegs>().regs);
            let kind = manifold_item::resolve_kind_key(regs.kinds(), &key("baton"))
                .expect("the baton kind");
            let component = regs
                .component_id(&format!("{}--public", key("baton")))
                .expect("the baton's synced part");
            let host = world
                .hecs_ref()
                .query::<&manifold_item::container::HostContainer>()
                .iter()
                .map(|(e, _)| e)
                .next()
                .expect("the holder's bag");
            let id =
                manifold_engine::entity_identity::durable_id(world, manifold_ecs::Entity(host));
            submit_item_txn(
                world,
                ItemTxn {
                    actor: ItemActor::Rule(None),
                    ops: vec![ItemOp::SetState {
                        at: SlotRef::index(ContainerRef::root(HostRef::Entity(id)), 0, slot),
                        expect_kind: kind,
                        expect_uid: None,
                        component,
                        value: vec![2, 0],
                    }],
                    key: None,
                    space: manifold_world::WorldSpaceId::DEFAULT,
                    peer: None,
                    origin: ItemOrigin::System("proofs-r7-a e2e"),
                },
            )
            .map(|_| ())
        })
        .unwrap()
        .expect("the write is submitted");
}

/// Two batons, the first charged, and a charm in the bag: the slots of the charged
/// baton and the other.
fn equipped(r: &mut Rig) -> (u32, u32) {
    give(&mut r.server, "baton");
    give(&mut r.server, "baton");
    give(&mut r.server, "charm");
    r.step(10);
    let batons: Vec<u32> = stacks(&mut r.server)
        .into_iter()
        .filter(|s| s.1 == key("baton"))
        .map(|s| s.0)
        .collect();
    assert_eq!(batons.len(), 2, "two batons: {:?}", stacks(&mut r.server));
    charge(&mut r.server, batons[0]);
    // The charge reaches the presser's machine.
    r.step(2 * proofs_r7_a_rig::LATENCY + 10);
    (batons[0], batons[1])
}

/// The ends each item heard, on the server: the charged baton's, the other baton's
/// and the charm's.
fn ends(server: &mut Server, charged: u32, other: u32) -> (i64, i64, i64) {
    let all = stacks(server);
    let of = |slot: u32| {
        let s = all.iter().find(|s| s.0 == slot).expect("the stack");
        s.2.get(1).copied().unwrap_or(0)
    };
    let charm = all.iter().find(|s| s.1 == key("charm")).expect("the charm");
    (
        of(charged),
        of(other),
        charm.2.first().copied().unwrap_or(0),
    )
}

fn settle(r: &mut Rig) {
    let rate = support::tick_rate(&mut r.server);
    r.step(rate + 2 * proofs_r7_a_rig::LATENCY + 10);
    r.until_answered();
}

#[test]
fn an_item_component_hears_the_end_for_its_item_alone() {
    let mut r = rig();
    let (charged, other) = equipped(&mut r);
    r.server.watch_scripts(&mut r.presser).unwrap();
    r.step(4);
    let before = r.presser.position();
    r.presser.press(&key("shove")).unwrap();
    r.step(4);
    assert!(
        r.presser.position().x - before.x > 0.05,
        "the charged baton's push moves the body: {before} -> {}",
        r.presser.position()
    );
    settle(&mut r);
    assert_eq!(
        ends(&mut r.server, charged, other),
        (1, 0, 1),
        "the charged baton heard its end once, the other baton not, the charm once: {:?}",
        stacks(&mut r.server)
    );
    assert!(r.presser.take_undone().is_empty(), "nothing taken back");
    assert!(
        r.presser.divergences().is_empty(),
        "{:?}",
        r.presser.divergences()
    );
    assert!(r.presser.local_problems().is_empty());
    assert!(r.notices().is_empty(), "{:#?}", r.notices());
    r.server.shutdown().unwrap();
}

#[test]
fn a_motion_started_before_a_reload_is_handled_after_it_by_the_same_rule() {
    let mut r = rig();
    let (charged, other) = equipped(&mut r);
    r.server.watch_scripts(&mut r.presser).unwrap();
    r.step(4);
    r.presser.press(&key("shove")).unwrap();
    r.step(2);
    // Save, before the push ends: the end handlers add 10, and a handler before them
    // moves the slots.
    let text = r.session.file("items.pta");
    let edited = text
        .replace("        ends += 1\n", "        ends += 10\n")
        .replace(
            "    predicted on entity.motion.ended {\n        ends += 10\n    }\n}\n\nitem Charm",
            "    predicted on press(@patina-r7-proofs-4-a:spot) {\n        if charged > 5 { ends += 100 }\n    }\n\n    predicted on entity.motion.ended {\n        ends += 10\n    }\n}\n\nitem Charm",
        );
    assert_eq!(edited.matches("ends += 10\n").count(), 2, "{edited}");
    assert!(edited.contains("ends += 100"), "{edited}");
    r.session
        .save("items.pta", &edited)
        .unwrap_or_else(|e| panic!("the edit compiles: {e:#?}"));
    support::reload::reloaded_on_presser(&mut r.server, &mut r.presser, &mut [], MOD);
    settle(&mut r);
    assert_eq!(
        ends(&mut r.server, charged, other),
        (10, 0, 10),
        "the end ran on the new code, the charged baton alone of the two: {:?}",
        stacks(&mut r.server)
    );
    assert!(
        r.presser.divergences().is_empty(),
        "{:?}",
        r.presser.divergences()
    );
    assert!(r.presser.local_problems().is_empty());
    assert!(r.notices().is_empty(), "{:#?}", r.notices());
    r.server.shutdown().unwrap();
}
