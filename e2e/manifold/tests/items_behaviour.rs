//! items-1 in the engine (`specs/items-1.md`): the test mod `tests/mods/patina-items`,
//! a lantern whose behaviour is an item (`item Lantern: Carried`).
//!
//! - a lantern given to a player becomes active in their bag (`Carried`), and its
//!   `on equipped` runs for that stack: its `var` and its `sync var` are written to the
//!   stack's state, in the mod's item components the build declared;
//! - a second lantern given merges into the first by the kind and its other data
//!   (state is no identity), and its vars by their rules: `fuel` by the count-weighted
//!   mean, `lightings` kept; it is the same active item, so nothing runs again;
//! - a candle's task, started when it becomes active, belongs to it: it burns while
//!   the candle is active, keeping its count on the stack, and once the candle is
//!   used up the task is cancelled and its `defer` runs.

mod support;

use manifold_mod_test::{ModTest, ServeOptions, Server};
use support::{Session, copy_sources, player_pack, write};

const MOD: &str = "patina-items";
const PLAYERS: &str = "patina-e2e-items";

/// One rig at a time in this binary. The harness's log is the process's, and a server
/// reads what was logged since it started, so another test's boot (its dev mod
/// loaded, its data stage's warnings that the kinds have no icon) would land in this
/// test's warnings or not by timing.
static ONE_RIG: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Rig {
    _session: Session,
    server: Server,
    client: manifold_mod_test::Client,
    _tmp: tempfile::TempDir,
    // Last, so the server is stopped before the next rig boots.
    _one: std::sync::MutexGuard<'static, ()>,
}

fn rig() -> Rig {
    // A test that failed holding it poisons nothing the next one needs.
    let one = ONE_RIG.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let mut session = Session::open(&dir, &[]);
    let lantern = session.file("lantern.pta");
    session
        .save("lantern.pta", &lantern)
        .expect("the lantern compiles");
    let candle = session.file("candle.pta");
    session
        .save("candle.pta", &candle)
        .expect("the candle compiles");
    // The players' body carries a bag: one list section, the owner's.
    let players = tmp.path().join(PLAYERS);
    player_pack(
        &players,
        PLAYERS,
        &[&format!(
            "\"manifold-item:container\": (layout: \"{PLAYERS}:bag\")"
        )],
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
    let booted = ModTest::at(&dir)
        .with_dev_mod(&players)
        .boot()
        .expect("the mod boots");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PLAYERS}:floor")),
        )
        .expect("a development session");
    let mut client = server.join("Holder").expect("a player joins");
    server.step_with(&mut [&mut client], 20).unwrap();
    Rig {
        _session: session,
        server,
        client,
        _tmp: tmp,
        _one: one,
    }
}

/// The bag's stacks: kind, count, and each patch entry's key and save-form bytes.
type Stack = (String, u32, Vec<(String, Vec<u8>)>);

fn bag(server: &mut Server) -> Vec<Stack> {
    server
        .read_world(|world| {
            let hecs = world.hecs_ref();
            let mut out = Vec::new();
            for (_, c) in hecs
                .query::<&manifold_item::container::HostContainer>()
                .iter()
            {
                for section in &c.0.sections {
                    if let manifold_item::container::SectionDataWire::Slots(slots) = &section.data {
                        for (_, st) in slots {
                            out.push((
                                st.kind.clone(),
                                st.count,
                                st.patch
                                    .set
                                    .iter()
                                    .map(|(k, _, v)| (k.clone(), v.clone()))
                                    .collect(),
                            ));
                        }
                    }
                }
            }
            out
        })
        .unwrap()
}

fn give(server: &mut Server, count: u32) {
    give_kind(server, "patina-items:lantern", count);
}

fn give_kind(server: &mut Server, kind: &'static str, count: u32) {
    server
        .with_world(move |world| {
            manifold_server_state::items::probe::give(world, "Holder", kind, count)
        })
        .unwrap()
        .expect("the give");
}

/// Use up the stack in the bag's first slot, by the server's own rule.
fn destroy_first(server: &mut Server) {
    use manifold_item::api::{ContainerRef, HostRef, ItemOp, SlotRef};
    use manifold_item::ops::{Count, SinkClass, SinkReason};
    use manifold_server_state::items::{ItemActor, ItemOrigin, ItemTxn, submit_item_txn};
    server
        .with_world(|world| {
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
                    ops: vec![ItemOp::Destroy {
                        from: SlotRef::index(ContainerRef::root(HostRef::Entity(id)), 0, 0),
                        count: Count::All,
                        sink: SinkReason::of(SinkClass::Destroy),
                        contents: None,
                        guard: None,
                    }],
                    key: None,
                    space: manifold_world::WorldSpaceId::DEFAULT,
                    peer: None,
                    origin: ItemOrigin::System("items-1 e2e"),
                },
            )
            .map(|_| ())
        })
        .unwrap()
        .expect("the use-up is submitted");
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

fn entry<'s>(stack: &'s Stack, key: &str) -> Option<&'s [u8]> {
    stack
        .2
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_slice())
}

/// The warnings naming the mod that the server logged while it ran ([`ONE_RIG`]
/// keeps every other test's out).
fn run_warnings(server: &Server) -> Vec<String> {
    server
        .warnings()
        .into_iter()
        .map(|w| w.message)
        .filter(|m| m.contains("patina-items"))
        .collect()
}

#[test]
fn an_items_state_is_kept_on_its_stack_and_merges_by_its_rules() {
    let mut rig = rig();
    give(&mut rig.server, 1);
    rig.server.step(10).unwrap();
    let stacks = bag(&mut rig.server);
    assert_eq!(stacks.len(), 1, "{stacks:?}");
    let lantern = &stacks[0];
    assert_eq!((lantern.0.as_str(), lantern.1), ("patina-items:lantern", 1));
    // `on equipped` ran once for the stack: lit once, one unit of fuel burnt.
    assert_eq!(
        entry(lantern, "patina-items:lantern"),
        Some(zigzag(1).as_slice()),
        "{lantern:?}"
    );
    assert_eq!(
        entry(lantern, "patina-items:lantern--public"),
        Some(99.0f64.to_le_bytes().as_slice()),
        "{lantern:?}"
    );

    // A second lantern merges into it: fuel by the mean of 99 and the new one's 100,
    // lightings kept; the same active item, so `on equipped` doesn't run again.
    give(&mut rig.server, 1);
    rig.server.step(10).unwrap();
    let stacks = bag(&mut rig.server);
    assert_eq!(stacks.len(), 1, "{stacks:?}");
    let lantern = &stacks[0];
    assert_eq!(lantern.1, 2);
    assert_eq!(
        entry(lantern, "patina-items:lantern"),
        Some(zigzag(1).as_slice())
    );
    assert_eq!(
        entry(lantern, "patina-items:lantern--public"),
        Some(99.5f64.to_le_bytes().as_slice())
    );
    let warnings = run_warnings(&rig.server);
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn an_items_task_runs_while_it_is_active_and_its_defer_when_it_stops() {
    let mut rig = rig();
    let rate = support::tick_rate(&mut rig.server);
    give_kind(&mut rig.server, "patina-items:candle", 1);
    // Three and a half seconds at the world's rate: the task starts as the candle
    // becomes active, within the first half second, and burns at 1 s, 2 s and 3 s.
    rig.server
        .step_with(&mut [&mut rig.client], rate * 3 + rate / 2)
        .unwrap();
    let stacks = bag(&mut rig.server);
    assert_eq!(stacks.len(), 1, "{stacks:?}");
    let candle = &stacks[0];
    assert_eq!(candle.0, "patina-items:candle");
    // `burnt`, once a second: the task resumed on the candle's own stack.
    let burnt = entry(candle, "patina-items:candle").expect("the candle's state");
    assert_eq!(burnt, zigzag(3).as_slice(), "{candle:?} at {rate} Hz");
    let told = |rig: &mut Rig| {
        rig.client
            .messages()
            .iter()
            .filter(|m| m.text == "The candle went out.")
            .count()
    };
    assert_eq!(told(&mut rig), 0, "it burns while it is active");
    destroy_first(&mut rig.server);
    rig.server
        .step_with(&mut [&mut rig.client], rate / 2)
        .unwrap();
    assert!(bag(&mut rig.server).is_empty());
    assert_eq!(told(&mut rig), 1, "its task ended and its `defer` ran");
    let warnings = run_warnings(&rig.server);
    assert!(warnings.is_empty(), "{warnings:?}");
}
