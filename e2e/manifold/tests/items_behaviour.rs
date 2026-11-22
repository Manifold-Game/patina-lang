//! items-1 in the engine (`specs/items-1.md`): the test mod `tests/mods/patina-items`.
//!
//! - a lantern given to a player becomes active in their bag (`Carried`), and its
//!   `on equipped` runs for that stack: its `var` and its `sync var` are written to the
//!   stack's state, in the mod's item components the build declared;
//! - a second lantern given merges into the first by the kind and its other data
//!   (state is no identity), and its vars by their rules: `fuel` by the count-weighted
//!   mean, `lightings` kept; it is the same active item, so nothing runs again;
//! - a split gives both halves the stack's vars, and the two are one carried item;
//! - a candle's task, started when it becomes active, belongs to it: it burns while
//!   the candle is active, keeping its count on the stack, and once the candle is
//!   used up the task is cancelled and its `defer` runs;
//! - a wand's cast is a predicted press: the presser's machine and the server agree,
//!   and the item's own cooldown holds a second cast for a second; its plain release
//!   runs on the server, in the release's reaction;
//! - the cast's charge (a `sync var` changed in predicted code) is spent on the
//!   presser's machine at the press, before the server's answer, which keeps it;
//! - client code on a player's machine reads the wand that player holds (`me.Wand`):
//!   -1 for none, its charges once given, and the server's change of them;
//! - a charm, one of a kind, keeps its vars through a save and a restart, and its
//!   holder coming back into the world runs `on load`, not `on equipped`;
//! - a save that changes an item's vars in a running session is refused, naming its
//!   item component (the session's are fixed), and the code that ran keeps running.
//!
//! Scrolling a hotbar past an item (an unequip, then an equip) is the engine's
//! `items_activity` test: this mod's players carry a bag, not a hotbar.

mod support;

use std::path::PathBuf;

use manifold_mod_test::{Client, ModTest, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, copy_sources, player_pack, write};

const MOD: &str = "patina-items";
const PLAYERS: &str = "patina-e2e-items";
const CAST: &str = "patina-items:cast";

/// One rig at a time in this binary. The harness's log is the process's, and a server
/// reads what was logged since it started, so another test's boot (its dev mod
/// loaded, its data stage's warnings that the kinds have no icon) would land in this
/// test's warnings or not by timing.
static ONE_RIG: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// [`ONE_RIG`], held for the test. A test that failed holding it poisons nothing the
/// next one needs.
fn one() -> std::sync::MutexGuard<'static, ()> {
    ONE_RIG.lock().unwrap_or_else(|e| e.into_inner())
}

/// The mod built under a temp folder, with the players' pack beside it.
struct Built {
    session: Session,
    tmp: tempfile::TempDir,
}

impl Built {
    fn dir(&self) -> PathBuf {
        self.tmp.path().join(MOD)
    }
    fn players(&self) -> PathBuf {
        self.tmp.path().join(PLAYERS)
    }
}

fn build() -> Built {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let mut session = Session::open(&dir, &[]);
    for file in [
        "lantern.pta",
        "candle.pta",
        "wand.pta",
        "charm.pta",
        "wand_hud.pta",
    ] {
        let src = session.file(file);
        if let Err(e) = session.save(file, &src) {
            panic!("{file} doesn't compile: {e:?}");
        }
    }
    // The players' body carries a bag (one list section, the owner's) and the wand's
    // HUD, client code.
    let players = tmp.path().join(PLAYERS);
    player_pack(
        &players,
        PLAYERS,
        &[
            &format!("\"manifold-item:container\": (layout: \"{PLAYERS}:bag\")"),
            "patina-items:wand_hud",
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
    Built { session, tmp }
}

/// A development session of the built mod, its world saved under the temp folder
/// when `saved`.
fn serve(built: &Built, saved: bool) -> Server {
    let booted = ModTest::at(built.dir())
        .with_dev_mod(built.players())
        .boot()
        .expect("the mod boots");
    let mut options = ServeOptions::default()
        .development()
        .fill_block(format!("{PLAYERS}:floor"));
    if saved {
        options = options.saves_in(built.tmp.path().join("saves"));
    }
    booted.serve_with(options).expect("a development session")
}

struct Rig {
    server: Server,
    client: Client,
    built: Built,
    // Last, so the server is stopped before the next rig boots.
    _one: std::sync::MutexGuard<'static, ()>,
}

fn rig() -> Rig {
    let one = one();
    let built = build();
    let mut server = serve(&built, false);
    let mut client = server.join("Holder").expect("a player joins");
    server.step_with(&mut [&mut client], 20).unwrap();
    Rig {
        server,
        client,
        built,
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

/// Submit the op `op` makes of the holder's bag (its root container), by the server's
/// own rule.
fn bag_op(
    server: &mut Server,
    op: impl FnOnce(manifold_item::api::ContainerRef) -> manifold_item::api::ItemOp + Send + 'static,
) {
    use manifold_item::api::{ContainerRef, HostRef};
    use manifold_server_state::items::{ItemActor, ItemOrigin, ItemTxn, submit_item_txn};
    server
        .with_world(move |world| {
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
                    ops: vec![op(ContainerRef::root(HostRef::Entity(id)))],
                    key: None,
                    space: manifold_world::WorldSpaceId::DEFAULT,
                    peer: None,
                    origin: ItemOrigin::System("items-1 e2e"),
                },
            )
            .map(|_| ())
        })
        .unwrap()
        .expect("the op is submitted");
}

/// Use up the stack in the bag's first slot.
fn destroy_first(server: &mut Server) {
    use manifold_item::api::{ItemOp, SlotRef};
    use manifold_item::ops::{Count, SinkClass, SinkReason};
    bag_op(server, |root| ItemOp::Destroy {
        from: SlotRef::index(root, 0, 0),
        count: Count::All,
        sink: SinkReason::of(SinkClass::Destroy),
        contents: None,
        guard: None,
    });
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
/// keeps every other test's out). The data stage's are left out: the fixture's kinds
/// have no icon, which it warns about, and a presser loads the mod's data on its own
/// machine while the server runs.
fn run_warnings(server: &Server) -> Vec<String> {
    server
        .warnings()
        .into_iter()
        .filter(|w| w.target != "manifold_server_state::data_stage")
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
            .filter(|m| support::is_text(&m.text, "The candle went out."))
            .count()
    };
    assert_eq!(told(&mut rig), 0, "it burns while it is active");
    destroy_first(&mut rig.server);
    rig.server
        .step_with(&mut [&mut rig.client], rate / 2)
        .unwrap();
    assert!(bag(&mut rig.server).is_empty());
    let tasks = rig
        .server
        .read_world(manifold_server_state::guest_tasks::records)
        .unwrap();
    let said: Vec<String> = rig
        .client
        .messages()
        .iter()
        .map(|m| m.text.clone())
        .collect();
    assert_eq!(
        told(&mut rig),
        1,
        "its task ended and its `defer` ran: tasks {tasks:?}, told {said:?}"
    );
    let warnings = run_warnings(&rig.server);
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn a_split_gives_both_halves_the_stacks_vars_and_they_are_one_item() {
    use manifold_item::api::{ItemOp, SlotRef};
    use manifold_item::ops::Count;
    let mut rig = rig();
    give(&mut rig.server, 2);
    rig.server.step(10).unwrap();
    let before = bag(&mut rig.server);
    assert_eq!(before.len(), 1, "{before:?}");
    assert_eq!(before[0].1, 2);
    bag_op(&mut rig.server, |root| ItemOp::Move {
        from: SlotRef::index(root.clone(), 0, 0),
        to: SlotRef::index(root, 0, 1),
        count: Count::One,
        guard: None,
    });
    rig.server.step(10).unwrap();
    let after = bag(&mut rig.server);
    assert_eq!(after.len(), 2, "{after:?}");
    // Both halves hold what the stack held, and `on equipped` ran for neither: the
    // two stacks of one identity are one carried item (its fuel would have burnt).
    for half in &after {
        assert_eq!(half.1, 1, "{after:?}");
        assert_eq!(half.2, before[0].2, "{after:?}");
    }
    assert_eq!(
        entry(&after[0], "patina-items:lantern--public"),
        Some(99.0f64.to_le_bytes().as_slice())
    );
    let warnings = run_warnings(&rig.server);
    assert!(warnings.is_empty(), "{warnings:?}");
}

/// The wand's charges (its `sync var`) and casts (its `var`), as the server holds them.
fn wand(server: &mut Server) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    let stacks = bag(server);
    let wand = stacks
        .iter()
        .find(|s| s.0 == "patina-items:wand")
        .expect("the wand");
    (
        entry(wand, "patina-items:wand--public").map(<[u8]>::to_vec),
        entry(wand, "patina-items:wand").map(<[u8]>::to_vec),
    )
}

/// The presser's ledger of predicted reactions, for a failure's message.
fn ledger(presser: &Presser) -> manifold_gameplay::reaction::ReactionLedger {
    presser
        .world()
        .resource::<manifold_client_state::reactions::ClientReactions>()
        .ledger
        .clone()
}

/// A cast: pressed for one input tick, let go at the next, and `settle` ticks more.
fn cast(server: &mut Server, presser: &mut Presser, settle: u32) {
    presser.press(CAST).unwrap();
    server
        .step_with_pressers(&mut [], &mut [presser], 1)
        .unwrap();
    server
        .step_with_pressers(&mut [], &mut [presser], settle)
        .unwrap();
}

#[test]
fn a_wands_cast_is_predicted_and_its_cooldown_is_the_items() {
    let _one = one();
    let built = build();
    let mut server = serve(&built, false);
    let mut presser = server
        .join_presser("Holder", PresserOptions::default())
        .expect("a predicting player joins");
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 40)
        .unwrap();
    give_kind(&mut server, "patina-items:wand", 1);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 20)
        .unwrap();
    let rate = support::tick_rate(&mut server);
    // A quarter second: the server has answered, and the second is not out.
    cast(&mut server, &mut presser, rate / 4);
    assert_eq!(wand(&mut server), (Some(zigzag(2)), Some(zigzag(1))));
    // Within the second, the item's cooldown holds the cast; the release still runs.
    cast(&mut server, &mut presser, rate / 4);
    assert_eq!(wand(&mut server), (Some(zigzag(2)), Some(zigzag(2))));
    // The second out: it casts again.
    server
        .step_with_pressers(&mut [], &mut [&mut presser], rate)
        .unwrap();
    cast(&mut server, &mut presser, rate / 4);
    assert_eq!(wand(&mut server), (Some(zigzag(1)), Some(zigzag(3))));
    // The presser's machine ran each press as the server did.
    assert!(
        presser.divergences().is_empty(),
        "{:?}",
        presser.divergences()
    );
    // Every press was answered: each retires once its answer is a while old
    // (the round trip's slack and `RETIRE_AFTER` past it).
    server
        .step_with_pressers(&mut [], &mut [&mut presser], rate)
        .unwrap();
    assert_eq!(
        presser.ledger_len(),
        0,
        "every press is answered and retired: {:?}",
        ledger(&presser)
    );
    let warnings = run_warnings(&server);
    assert!(warnings.is_empty(), "{warnings:?}");
}

/// R12.4 (owner decision D2): a cast's charge is spent on the presser's machine at
/// once. With every answer four ticks away, the presser's own wand shows 2 charges
/// from the press on while the server's still holds 3; the server's answer matches,
/// its container brings 2 with the mark that covers the prediction, and nothing is
/// taken back or diverges.
#[test]
fn a_wands_charge_is_spent_on_the_pressers_machine_at_once() {
    const WAND: &str = "patina-items:wand";
    const CHARGES: &str = "patina-items:wand--public";
    let _one = one();
    let built = build();
    let mut server = serve(&built, false);
    let mut presser = server
        .join_presser(
            "Holder",
            PresserOptions {
                latency_ticks: 4,
                ..Default::default()
            },
        )
        .expect("a predicting player joins");
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 40)
        .unwrap();
    server.watch_scripts(&mut presser).unwrap();
    give_kind(&mut server, WAND, 1);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 20)
        .unwrap();
    let shown = |p: &Presser| p.shown_item_state(WAND, CHARGES);
    assert_eq!(
        shown(&presser),
        Some(zigzag(3)),
        "the wand reached the presser"
    );
    presser.press(CAST).unwrap();
    assert_eq!(shown(&presser), Some(zigzag(2)), "spent at the press");
    // Its starting value, which the stack does not carry until a write.
    assert_eq!(wand(&mut server).0, None, "the server has not played it");
    let rate = support::tick_rate(&mut server);
    server
        .step_with_pressers(&mut [], &mut [&mut presser], 1)
        .unwrap();
    server
        .step_with_pressers(&mut [], &mut [&mut presser], rate / 2)
        .unwrap();
    assert_eq!(wand(&mut server).0, Some(zigzag(2)), "the server spent it");
    assert_eq!(shown(&presser), Some(zigzag(2)), "the container brought it");
    assert!(presser.take_undone().is_empty(), "nothing was taken back");
    assert!(
        presser.divergences().is_empty(),
        "{:?}",
        presser.divergences()
    );
    assert!(
        presser.local_problems().is_empty(),
        "{:?}",
        presser.local_problems()
    );
    // The answer matched and the mark covered the write: the press retires once
    // its answer is a while old.
    server
        .step_with_pressers(&mut [], &mut [&mut presser], rate)
        .unwrap();
    assert_eq!(
        presser.ledger_len(),
        0,
        "every press is answered and retired: {:?}",
        ledger(&presser)
    );
    assert_eq!(shown(&presser), Some(zigzag(2)));
    let warnings = run_warnings(&server);
    assert!(warnings.is_empty(), "{warnings:?}");
}

/// The charm's state (`worn`, then `loads`), as the server holds it.
fn charm(server: &mut Server) -> Option<Vec<u8>> {
    let stacks = bag(server);
    let charm = stacks
        .iter()
        .find(|s| s.0 == "patina-items:charm")
        .expect("the charm");
    entry(charm, "patina-items:charm").map(<[u8]>::to_vec)
}

#[test]
fn a_unique_items_vars_save_and_its_holders_return_runs_on_load() {
    let _one = one();
    let built = build();
    let mut server = serve(&built, true);
    let mut client = server.join("Holder").expect("a player joins");
    server.step_with(&mut [&mut client], 20).unwrap();
    give_kind(&mut server, "patina-items:charm", 1);
    server.step_with(&mut [&mut client], 10).unwrap();
    // Put on once; never loaded.
    let worn_once = [zigzag(1), zigzag(0)].concat();
    assert_eq!(charm(&mut server), Some(worn_once));
    // Saved, stopped, started again; the holder comes back into the world with it.
    drop(client);
    server.shutdown().unwrap();
    let mut server = serve(&built, true);
    let mut client = server.join("Holder").expect("the player joins again");
    server.step_with(&mut [&mut client], 40).unwrap();
    // Its vars were kept, and the return ran `on load`, not `on equipped`.
    let loaded_once = [zigzag(1), zigzag(1)].concat();
    assert_eq!(charm(&mut server), Some(loaded_once));
    let warnings = run_warnings(&server);
    assert!(warnings.is_empty(), "{warnings:?}");
}

/// I-E6 (step 1): a session's item components are fixed, so a save that changes an
/// item's vars is refused, naming its component, and the code that ran keeps running.
/// (Before, the new code read each stack's state against the old shape: a var put
/// before another read the other's bytes.)
#[test]
fn a_save_that_changes_an_items_vars_is_refused_and_the_old_code_keeps_running() {
    let mut rig = rig();
    let lantern = rig.built.session.file("lantern.pta");
    let edited = lantern.replace(
        "    var lightings = 0\n",
        "    var wicks = 2\n    var lightings = 0\n",
    );
    assert_ne!(edited, lantern);
    rig.built
        .session
        .save("lantern.pta", &edited)
        .expect("the edit compiles");
    support::reload::refused_with(&mut rig.server, &mut [&mut rig.client], MOD);
    let words = support::reload::refusal_words(&rig.client);
    assert!(
        words.contains("item component `patina-items:lantern`"),
        "{words}"
    );
    // The code that ran keeps running against the stacks' state: lit once.
    give(&mut rig.server, 1);
    rig.server.step_with(&mut [&mut rig.client], 10).unwrap();
    let stacks = bag(&mut rig.server);
    assert_eq!(
        entry(&stacks[0], "patina-items:lantern"),
        Some(zigzag(1).as_slice()),
        "{stacks:?}"
    );
}

/// The wand's HUD's client vars (charges, frames read) on `viewer`'s machine this frame.
fn hud(viewer: &mut manifold_mod_test::Viewer) -> Option<Vec<i64>> {
    viewer.frame(1.0 / 60.0);
    let me = viewer.local_player()?;
    viewer
        .component(me.entity, "patina-items:wand_hud--client")
        .map(|bytes| support::ints(&bytes))
}

/// A rule sets the charges of the wand in the bag's first slot.
fn set_charges(server: &mut Server, charges: i64) {
    use manifold_item::api::{ContainerRef, HostRef, ItemOp, SlotRef};
    use manifold_server_state::items::{ItemActor, ItemOrigin, ItemRegs, ItemTxn, submit_item_txn};
    server
        .with_world(move |world| {
            let regs = std::sync::Arc::clone(&world.resource::<ItemRegs>().regs);
            let kind = manifold_item::resolve_kind_key(regs.kinds(), "patina-items:wand")
                .expect("the wand kind");
            let component = regs
                .component_id("patina-items:wand--public")
                .expect("the wand's synced part");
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
                        at: SlotRef::index(ContainerRef::root(HostRef::Entity(id)), 0, 0),
                        expect_kind: kind,
                        expect_uid: None,
                        component,
                        value: zigzag(charges),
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
        .expect("the write is submitted");
}

/// R12.3: client code on a player's machine reads the wand that player holds
/// (`me.Wand`), as their machine shows it: none before it is given, its charges
/// once given, and the server's change of them.
#[test]
fn client_code_reads_the_wand_its_player_holds() {
    let _one = one();
    let built = build();
    let mut server = serve(&built, false);
    let mut viewer = server
        .join_viewer("Holder", manifold_mod_test::ViewerOptions::default())
        .expect("a player's machine joins");
    server
        .step_with_viewers(&mut [], &mut [&mut viewer], 40)
        .unwrap();
    let charges = |viewer: &mut manifold_mod_test::Viewer| hud(viewer).map(|vars| vars[0]);
    assert_eq!(
        charges(&mut viewer),
        Some(-1),
        "no wand yet: {:?}",
        viewer.problems()
    );
    give_kind(&mut server, "patina-items:wand", 1);
    server
        .step_with_viewers(&mut [], &mut [&mut viewer], 20)
        .unwrap();
    assert_eq!(charges(&mut viewer), Some(3), "{:?}", viewer.problems());
    set_charges(&mut server, 2);
    server
        .step_with_viewers(&mut [], &mut [&mut viewer], 20)
        .unwrap();
    assert_eq!(charges(&mut viewer), Some(2), "{:?}", viewer.problems());
    let warnings = run_warnings(&server);
    assert!(warnings.is_empty(), "{warnings:?}");
}
