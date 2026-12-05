//! An item hears the ends of the motions its own handlers started, for that item
//! alone (decisions, "Input and prediction"; owner, 2026-12-05, Q42), on the test mod
//! `tests/mods/patina-r8-motions-items`: the presser's bag holds two wands, one of a
//! kind each and both active (`Carried`); an armed wand zips its holder east for half
//! a second on `zip`, and the body's `Hook` shoves it on `shove`. The wands and `Hook`
//! count the ends of predicted motions they hear.
//!
//! - `an_item_hears_only_the_ends_of_its_own_motions`: the body's own shove ends
//!   heard by `Hook` alone; the armed wand's zip ends heard by that wand and `Hook`,
//!   not by the other wand; on the presser's machine and the server alike, nothing
//!   undone or failed.
//! - `an_items_motion_started_before_a_reload_is_handled_after_it_by_the_same_rule`:
//!   the wand's code reloads on both machines while its zip runs, its handler now
//!   counting 10 an end; the time runs out after the reload, and the reloaded handler
//!   runs once, for the wand that started the zip alone.

mod support;

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, copy_sources, player_pack};

const MOD: &str = "patina-r8-motions-items";
const PACK: &str = "patina-e2e-r8-motions-items";
const WAND: &str = "patina-r8-motions-items:wand";
const WAND_PART: &str = "patina-r8-motions-items:wand--public";
const HOOK_PART: &str = "patina-r8-motions-items:hook--public";
/// Latency, in harness steps (ticks), each way a server message waits.
const LATENCY: u32 = 6;

struct Rig {
    session: Session,
    server: Server,
    presser: Presser,
    body: u64,
    _tmp: tempfile::TempDir,
}

fn key(name: &str) -> String {
    format!("{MOD}:{name}")
}

/// The mod built, the players' pack (a body with `Hook` and a bag), a development
/// session serving them, a predicting player joined, two wands in its bag, the
/// second armed.
fn rig() -> Rig {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let players = tmp.path().join(PACK);
    let container = format!("\"manifold-item:container\": (layout: \"{PACK}:bag\")");
    player_pack(&players, PACK, &[&key("hook"), HOOK_PART, &container], true);
    support::write(
        &players,
        "data/container_layouts/bag.ron",
        &format!(
            r#"ContainerLayout(
    id: "{PACK}:bag",
    hosts: [Entity],
    audience: Owner,
    acl: Entries([(principal: Owner, allow: [View, Deposit, Withdraw, Manage])]),
    sections: [ Section(name: "bag", topology: List(6)) ],
)
"#
        ),
    );
    let booted = ModTest::at(&dir)
        .with_dev_mod(&players)
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.path().join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut presser = server
        .join_presser(
            "Presser",
            PresserOptions {
                latency_ticks: LATENCY,
                predict_movement: true,
            },
        )
        .expect("a predicting player joins");
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 60)
        .unwrap();
    let player = presser.player_id().expect("joined");
    let body = support::body_of(&mut server, player).expect("its body");
    presser.predict_from_now().unwrap();
    let mut r = Rig {
        session,
        server,
        presser,
        body,
        _tmp: tmp,
    };
    r.step(10);
    for _ in 0..2 {
        r.server
            .with_world(|world| {
                manifold_server_state::items::probe::give(world, "Presser", WAND, 1)
            })
            .unwrap()
            .expect("a wand for the presser");
        r.step(10);
    }
    r.arm_second();
    r.step(2 * LATENCY + 10);
    support::watch(&mut r.server, &mut r.presser, &mut []);
    r
}

fn zigzag(n: i64) -> Vec<u8> {
    let mut v = ((n << 1) ^ (n >> 63)) as u64;
    let mut out = Vec::new();
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return out;
        }
        out.push(b | 0x80);
    }
}

impl Rig {
    fn step(&mut self, n: u32) {
        self.server
            .step_with_pressers(&mut [], &mut [&mut self.presser], n)
            .unwrap();
    }

    /// A rule arms the wand in the bag's second slot (`armed` 1, `ends` 0).
    fn arm_second(&mut self) {
        use manifold_item::api::{ContainerRef, HostRef, ItemOp, SlotRef};
        use manifold_server_state::items::{
            ItemActor, ItemOrigin, ItemRegs, ItemTxn, submit_item_txn,
        };
        let body = self.body;
        self.server
            .with_world(move |world| {
                let regs = std::sync::Arc::clone(&world.resource::<ItemRegs>().regs);
                let kind =
                    manifold_item::resolve_kind_key(regs.kinds(), WAND).expect("the wand kind");
                let component = regs
                    .component_id(WAND_PART)
                    .expect("the wand's synced part");
                let entity = manifold_ecs::Entity::from_bits(body).expect("an entity");
                // A wand is unique: the write names the uid it expects.
                let uid = world
                    .hecs_ref()
                    .get::<&manifold_item::container::HostContainer>(entity.0)
                    .expect("a bag")
                    .0
                    .sections
                    .iter()
                    .find_map(|section| match &section.data {
                        manifold_item::container::SectionDataWire::Slots(slots) => slots
                            .iter()
                            .find(|(i, st)| *i == 1 && st.kind == WAND)
                            .map(|(_, st)| st.uid),
                        _ => None,
                    })
                    .expect("the second wand")
                    .and_then(manifold_item::ItemUid::new);
                let id = manifold_engine::entity_identity::durable_id(world, entity);
                submit_item_txn(
                    world,
                    ItemTxn {
                        actor: ItemActor::Rule(None),
                        ops: vec![ItemOp::SetState {
                            at: SlotRef::index(ContainerRef::root(HostRef::Entity(id)), 0, 1),
                            expect_kind: kind,
                            expect_uid: uid,
                            component,
                            value: [zigzag(1), zigzag(0)].concat(),
                        }],
                        key: None,
                        space: manifold_world::WorldSpaceId::DEFAULT,
                        peer: None,
                        origin: ItemOrigin::System("r8 motions-items e2e"),
                    },
                )
                .map(|_| ())
            })
            .unwrap()
            .expect("the arming is submitted");
    }

    /// Each wand's synced vars (`armed`, `ends`) as the server holds them, by slot.
    fn held_wands(&mut self) -> Vec<(u32, Vec<i64>)> {
        let body = self.body;
        self.server
            .with_world(move |world| {
                let e = manifold_ecs::Entity::from_bits(body).expect("an entity").0;
                let hecs = world.hecs_ref();
                let c = hecs
                    .get::<&manifold_item::container::HostContainer>(e)
                    .expect("a bag");
                let mut out = Vec::new();
                for section in &c.0.sections {
                    if let manifold_item::container::SectionDataWire::Slots(slots) = &section.data {
                        for (i, st) in slots {
                            if st.kind != WAND {
                                continue;
                            }
                            let ints = st
                                .patch
                                .set
                                .iter()
                                .find(|(k, _, _)| k == WAND_PART)
                                .map_or(vec![0, 0], |(_, _, v)| support::ints(v));
                            out.push((*i, ints));
                        }
                    }
                }
                out.sort();
                out
            })
            .unwrap()
    }

    /// Each wand's synced vars as the presser's own machine shows them, in bag order.
    fn shown_wands(&self) -> Vec<Vec<i64>> {
        use manifold_item::container::SectionData;
        let own = manifold_client_state::items::own_container(self.presser.world())
            .expect("the presser's own bag");
        let regs = own.regs();
        let kind = manifold_item::resolve_kind_key(regs.kinds(), WAND).expect("the wand kind");
        let id = regs.component_id(WAND_PART).expect("the wand's part");
        let mut out = Vec::new();
        for section in &own.record.sections {
            let SectionData::Slots(slots) = section else {
                continue;
            };
            for stack in slots.iter().flatten() {
                if stack.kind() != kind {
                    continue;
                }
                let v = manifold_server_state::script_host::amounts::state_value(regs, stack, id)
                    .ok()
                    .flatten();
                out.push(v.map_or(vec![0, 0], |v| support::ints(&v)));
            }
        }
        out
    }

    /// `Hook`'s count of ends, as the presser's machine shows it and the server holds
    /// it.
    fn hook(&mut self) -> (i64, i64) {
        let shown = self
            .presser
            .shown(HOOK_PART)
            .map_or(0, |b| support::ints(&b).first().copied().unwrap_or(0));
        let held = support::ints(&support::part(&mut self.server, self.body, HOOK_PART))
            .first()
            .copied()
            .unwrap_or(0);
        (shown, held)
    }

    /// The presser's x, as its own machine predicts it.
    fn x(&self) -> f32 {
        self.presser
            .predicted_at(self.presser.next_input_tick() - 1)
            .unwrap()
            .x
    }

    /// Press `action` and let its motion (half a second) run out and be answered.
    fn run_out(&mut self, action: &str) {
        self.presser.press(&key(action)).unwrap();
        let rate = support::tick_rate(&mut self.server);
        self.step(rate / 2 + 4);
        self.until_answered();
        self.step(2 * LATENCY + 4);
    }

    fn until_answered(&mut self) {
        for _ in 1..300 {
            self.step(1);
            if self.presser.ledger_len() == 0 {
                return;
            }
        }
        panic!("no answer: {:?}", support::notices(&mut self.server));
    }
}

/// [Q42] An item hears the end of a motion only when its own handler started it, and
/// then for the item that started it alone. A body component hears every end on its
/// body.
#[test]
fn an_item_hears_only_the_ends_of_its_own_motions() {
    let mut r = rig();
    assert_eq!(
        r.held_wands(),
        vec![(0, vec![0, 0]), (1, vec![1, 0])],
        "two wands, the second armed"
    );
    assert_eq!(r.shown_wands(), vec![vec![0, 0], vec![1, 0]]);

    // The body's own shove: Hook hears its end; neither wand does.
    let start = r.x();
    r.run_out("shove");
    assert!(
        r.x() > start + 0.3,
        "the shove moved the body: {start} to {}",
        r.x()
    );
    assert_eq!(
        r.hook(),
        (1, 1),
        "Hook heard the shove's end on both machines"
    );
    assert_eq!(r.held_wands(), vec![(0, vec![0, 0]), (1, vec![1, 0])]);
    assert_eq!(r.shown_wands(), vec![vec![0, 0], vec![1, 0]]);

    // The armed wand's zip: that wand hears its end (timed out), the other wand does
    // not, and Hook hears it as a body component.
    let start = r.x();
    r.run_out("zip");
    assert!(
        (r.x() - start - 0.5).abs() < 0.05,
        "half a second at 1 m/s: {start} to {}",
        r.x()
    );
    assert_eq!(
        r.held_wands(),
        vec![(0, vec![0, 0]), (1, vec![1, 1])],
        "the zip's end, heard by the wand that started it alone, on the server"
    );
    assert_eq!(
        r.shown_wands(),
        vec![vec![0, 0], vec![1, 1]],
        "and on the presser's machine"
    );
    assert_eq!(r.hook(), (2, 2), "Hook heard the zip's end too");
    support::quiet(&mut r.presser);
    let n = support::notices(&mut r.server);
    assert!(n.is_empty(), "{n:#?}");
    r.server.shutdown().unwrap();
}

/// [2903, the item half] A motion an item started before a code reload has its end
/// handled after it by the same rule: the reloaded handler, once, for the item that
/// started it alone.
#[test]
fn an_items_motion_started_before_a_reload_is_handled_after_it_by_the_same_rule() {
    let mut r = rig();
    let start = r.x();
    r.presser.press(&key("zip")).unwrap();
    r.step(4);
    assert_eq!(
        r.shown_wands(),
        vec![vec![0, 0], vec![1, 0]],
        "not ended yet"
    );
    let src = r.session.file("wand.pta");
    let edited = src.replace("ends += 1", "ends += 10");
    assert_ne!(src, edited);
    r.session
        .save("wand.pta", &edited)
        .unwrap_or_else(|e| panic!("the edit compiles: {e:#?}"));
    support::reload::reloaded_on_presser(&mut r.server, &mut r.presser, &mut [], MOD);
    assert!(r.x() > start, "the zip ran up to the reload");
    assert_eq!(
        r.shown_wands(),
        vec![vec![0, 0], vec![1, 0]],
        "not ended yet"
    );
    let rate = support::tick_rate(&mut r.server);
    r.step(rate);
    assert!(
        (r.x() - start - 0.5).abs() < 0.05,
        "half a second at 1 m/s: {start} to {}",
        r.x()
    );
    assert_eq!(
        r.shown_wands(),
        vec![vec![0, 0], vec![1, 10]],
        "the end, after the reload, ran the reloaded handler once, for the wand that \
         started it"
    );
    r.until_answered();
    r.step(2 * LATENCY + 4);
    assert_eq!(
        r.held_wands(),
        vec![(0, vec![0, 0]), (1, vec![1, 10])],
        "and once on the server"
    );
    assert_eq!(r.hook(), (1, 1), "Hook heard it once");
    support::quiet(&mut r.presser);
    let n = support::notices(&mut r.server);
    assert!(n.is_empty(), "{n:#?}");
    r.server.shutdown().unwrap();
}
