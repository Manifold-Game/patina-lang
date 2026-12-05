//! A removed mod's things kept offline and restored (docs/decisions.md, "When a mod is
//! removed"), the server's start report of what is offline, and `/mods purge`.
//!
//! The game (`patina-r7-engine-levers`) declares a block, an item kind and the world's
//! `Waiter`, whose first join starts a paused call that waits ten minutes. A second mod
//! (`patina-r8-purge-visits`), always loaded, puts `Visits` on the same world carrier and
//! counts every join. Saved with a widget placed, two tokens in ada's bag and the call
//! paused, then started without the game: the widget is the unknown placeholder, ada's
//! tokens an unusable placeholder, the waiter an offline record on the world's one carrier
//! (which keeps counting visits) and the call kept, and the start report names each under
//! the game. Started with the game again: every one is back as it was (the widget, the two
//! tokens, the waiter's count of joins, the same paused call) on the same one carrier, and
//! nothing is reported offline.
//!
//! Purged instead (`/mods purge <game>`, then `confirm`) while the game is away, the next
//! start drops it all for good: the widget is air, the tokens destroyed (one burn in the
//! item ledger), the waiter's record and its call gone, and nothing is reported offline;
//! the game put back starts over, a fresh waiter on the same carrier.

mod support;

use std::path::Path;

use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use manifold_server_state::offline_report::OfflineReport;
use support::{Session, home, ints, player_pack, write};

const GAME: &str = "patina-r7-engine-levers";
const PACK: &str = "patina-r7-engine-levers-players";
const WAITER: &str = "patina-r7-engine-levers:waiter";
const WAITER_PUBLIC: &str = "patina-r7-engine-levers:waiter--public";
const WIDGET: &str = "patina-r7-engine-levers:widget";
const TOKEN: &str = "patina-r7-engine-levers:token";
const AT: [i32; 3] = [3, 1, 3];
const OTHER: &str = "patina-r8-purge-visits";
const VISITS: &str = "patina-r8-purge-visits:visits";
const VISITS_PUBLIC: &str = "patina-r8-purge-visits:visits--public";

fn game(dir: &Path) {
    write(
        dir,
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
wasm = \"levers.component.wasm\"
data_format = 1

[assets]
dir = \"assets\"

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(
        dir,
        "scripts/waiter.pta",
        "// The world's: the first join starts a call that waits ten minutes.
component Waiter {
    sync var joins = 0
    sync var woke = 0

    on player_joined(player: Player) {
        joins += 1
        if joins == 1 {
            start sleep()
        }
    }

    fn sleep() {
        wait 600s
        woke += 1
    }
}
",
    );
    write(
        dir,
        "data/scope_components/world.ron",
        &format!(
            "ScopeComponents(\n    id: \"{GAME}:world\",\n    scope: World,\n    components: [\"{WAITER}\"],\n)\n"
        ),
    );
    write(
        dir,
        "data/items/token.ron",
        &format!("ItemKind(id: \"{TOKEN}\", components: {{ \"manifold:max_stack\": 16 }})\n"),
    );
    write(
        dir,
        "assets/blocks/widget.ron",
        &format!(
            "Block(name: \"{WIDGET}\", is_solid: true, render_pass: Opaque,
    textures: All(\"{GAME}:block/widget\"))
"
        ),
    );
    write(
        dir,
        "data/declarations/blocks.ron",
        "[\"blocks/widget.ron\"]\n",
    );
}

/// The other mod: its `Visits`, on the same world carrier, counts every join.
fn other(dir: &Path) {
    write(
        dir,
        "mod.toml",
        &format!(
            "[package]
id = \"{OTHER}\"
name = \"{OTHER}\"
display_name = \"{OTHER}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"visits.component.wasm\"
data_format = 1

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(
        dir,
        "scripts/visits.pta",
        "// The world's: every join counted.
component Visits {
    sync var joins = 0

    on player_joined(player: Player) {
        joins += 1
    }
}
",
    );
    write(
        dir,
        "data/scope_components/world.ron",
        &format!(
            "ScopeComponents(\n    id: \"{OTHER}:world\",\n    scope: World,\n    components: [\"{VISITS}\"],\n)\n"
        ),
    );
}

fn players(dir: &Path) {
    player_pack(
        dir,
        PACK,
        &[&format!(
            "\"manifold-item:container\": (layout: \"{PACK}:bag\")"
        )],
        true,
    );
    write(
        dir,
        "data/container_layouts/bag.ron",
        &format!(
            r#"ContainerLayout(
    id: "{PACK}:bag",
    hosts: [Entity],
    audience: Owner,
    acl: Entries([(principal: Owner, allow: [View, Deposit, Withdraw, Manage])]),
    sections: [ Section(name: "bag", topology: List(9)) ],
)
"#
        ),
    );
}

fn serve(tmp: &Path, with_game: bool) -> Server {
    let mut test = ModTest::at(tmp.join(PACK)).with_dev_mod(tmp.join(OTHER));
    if with_game {
        test = test.with_dev_mod(tmp.join(GAME));
    }
    test.boot()
        .expect("the mods boot")
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session")
}

fn join(server: &mut Server) -> Client {
    let mut ada = server.join("ada").expect("ada joins");
    server.step_with(&mut [&mut ada], 40).unwrap();
    ada
}

/// What the server reported offline when it started.
fn offline(server: &mut Server) -> OfflineReport {
    server
        .with_world(|world| {
            world
                .contains_resource::<OfflineReport>()
                .then(|| world.resource::<OfflineReport>().clone())
        })
        .unwrap()
        .expect("the start report")
}

/// The kinds and counts in every bag of the world.
fn bags(server: &mut Server) -> Vec<(String, u32)> {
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
                        for (_, stack) in slots {
                            out.push((stack.kind.clone(), stack.count));
                        }
                    }
                }
            }
            out
        })
        .unwrap()
}

/// The waiter's carrier, when the waiter is loaded.
fn waiter(server: &mut Server) -> Option<u64> {
    server
        .with_world(|world| {
            let id = patina_manifold::decls::type_id(WAITER);
            let mut found = None;
            for (e, c) in world
                .hecs_ref()
                .query::<&manifold_engine::DynComponents>()
                .iter()
            {
                if c.get_bytes(id).is_some() {
                    found = Some(manifold_ecs::Entity(e).to_bits());
                }
            }
            found
        })
        .unwrap()
}

/// The default world's scope carriers: each one's entity and lasting id.
fn world_carriers(server: &mut Server) -> Vec<(u64, u64)> {
    let carriers: Vec<u64> = server
        .with_world(|world| {
            world
                .hecs_ref()
                .query::<&manifold_ecs::Tracked<manifold_engine::scope_carrier::ScopeCarrier>>()
                .iter()
                .filter(|(_, c)| c.get().0 == manifold_engine::scope_carrier::Scope::World)
                .map(|(e, _)| manifold_ecs::Entity(e).to_bits())
                .collect()
        })
        .unwrap();
    carriers
        .into_iter()
        .map(|e| (e, support::durable(server, e)))
        .collect()
}

/// The world's one carrier, by its lasting id: there is exactly one.
fn the_carrier(server: &mut Server, when: &str) -> (u64, u64) {
    let carriers = world_carriers(server);
    assert_eq!(carriers.len(), 1, "{when}: one world carrier: {carriers:?}");
    carriers[0]
}

/// The other mod's count of joins on `carrier`.
fn visits(server: &mut Server, carrier: u64) -> Vec<i64> {
    ints(&support::part(server, carrier, VISITS_PUBLIC))
}

/// Let ada run `line`; the console lines it answered with.
fn ask(server: &mut Server, ada: &mut Client, line: &str, expect: &str) -> String {
    let before = ada.console().len();
    ada.send_console(line);
    for _ in 0..200 {
        server.step_with(&mut [&mut *ada], 1).unwrap();
        let said: Vec<String> = ada.console()[before..]
            .iter()
            .filter_map(|f| f.plain.clone())
            .collect();
        if said.iter().any(|l| l.contains(expect)) {
            return said.join("\n");
        }
    }
    let said: Vec<String> = ada.console()[before..]
        .iter()
        .map(|f| format!("{:?} {} {:?} {:?}", f.severity, f.key, f.args, f.plain))
        .collect();
    panic!("`{line}` answered without {expect:?}: {said:#?}");
}

/// The purges the server holds for its next start.
fn pending_purges(server: &mut Server) -> Vec<String> {
    server
        .with_world(|world| {
            world
                .resource::<manifold_server_state::mod_purge::ModPurges>()
                .pending()
                .keys()
                .cloned()
                .collect()
        })
        .unwrap()
}

/// The item ledger's burns since this start.
fn burns(server: &mut Server) -> u64 {
    server
        .with_world(|world| {
            world
                .resource::<manifold_server_state::items::ItemLedger>()
                .tally()
                .burns
        })
        .unwrap()
}

/// The ids of the game's paused calls.
fn calls(server: &mut Server) -> Vec<u64> {
    support::tasks(server, GAME)
        .into_iter()
        .map(|(_, r)| r.id)
        .collect()
}

/// What the first session leaves: the world carrier's lasting id and the game's paused
/// call.
struct First {
    carrier: u64,
    paused: Vec<u64>,
}

/// Build both mods, then play the first session with the game: a widget, two tokens in
/// ada's bag, and the waiter's paused call, all on the world's one carrier.
fn first_session(tmp: &Path) -> First {
    home();
    let dir = tmp.join(GAME);
    game(&dir);
    Session::open(&dir, &[])
        .build()
        .unwrap_or_else(|e| panic!("the game builds: {e:#?}"));
    let other_dir = tmp.join(OTHER);
    other(&other_dir);
    Session::open(&other_dir, &[])
        .build()
        .unwrap_or_else(|e| panic!("the other mod builds: {e:#?}"));
    players(&tmp.join(PACK));

    let mut server = serve(tmp, true);
    assert!(
        offline(&mut server).is_empty(),
        "nothing offline in a new world"
    );
    let mut ada = join(&mut server);
    server.set_block(AT, WIDGET).unwrap();
    server
        .with_world(|world| manifold_server_state::items::probe::give(world, "ada", TOKEN, 2))
        .unwrap()
        .expect("the give");
    server.step_with(&mut [&mut ada], 20).unwrap();
    assert_eq!(server.block_at(AT).unwrap().as_deref(), Some(WIDGET));
    assert_eq!(bags(&mut server), [(TOKEN.to_string(), 2)]);
    let (entity, carrier) = the_carrier(&mut server, "with the game");
    assert_eq!(
        waiter(&mut server),
        Some(entity),
        "the waiter is on the world's carrier"
    );
    assert_eq!(ints(&support::part(&mut server, entity, WAITER_PUBLIC)), [1, 0]);
    assert_eq!(visits(&mut server, entity), [1]);
    let paused = calls(&mut server);
    assert_eq!(paused.len(), 1, "the waiter's call is paused");
    drop(ada);
    server.shutdown().unwrap();
    First { carrier, paused }
}

#[test]
fn a_removed_mods_things_are_kept_offline_reported_and_restored() {
    let tmp = tempfile::tempdir().unwrap();
    let first = first_session(tmp.path());

    // Without the game: everything of it is kept offline, and the start report says so.
    let mut server = serve(tmp.path(), false);
    let report = offline(&mut server);
    let things = report
        .mods
        .get(GAME)
        .unwrap_or_else(|| panic!("the game's things are reported: {report:#?}"));
    assert_eq!(things.blocks.get(WIDGET), Some(&1), "{report:#?}");
    assert!(things.components.contains_key(WAITER), "{report:#?}");
    assert_eq!(things.items.get(TOKEN), Some(&1), "one stack: {report:#?}");
    assert_eq!(things.paused_calls, 1, "{report:#?}");
    assert_eq!(report.mods.len(), 1, "only the game's: {report:#?}");
    // The world's carrier is the same one, without the waiter, its call kept.
    let (entity, carrier) = the_carrier(&mut server, "without the game");
    assert_eq!(carrier, first.carrier, "the world's own carrier");
    assert!(waiter(&mut server).is_none(), "the waiter is offline");
    assert_eq!(
        calls(&mut server),
        first.paused,
        "the call is kept on the carrier, not run"
    );
    let mut ada = join(&mut server);
    let block = server.block_at(AT).unwrap().unwrap_or_default();
    assert_ne!(block, WIDGET);
    assert!(
        block.contains("unknown"),
        "the widget is the unknown placeholder: {block}"
    );
    // Ada's two tokens are kept as saved, a kind this session doesn't know: an
    // unusable placeholder.
    assert_eq!(bags(&mut server), [(TOKEN.to_string(), 2)]);
    let known = server
        .with_world(|world| {
            let regs = &world
                .resource::<manifold_server_state::items::ItemRegs>()
                .regs;
            manifold_item::resolve_kind_key(regs.kinds(), TOKEN).is_some()
        })
        .unwrap();
    assert!(!known, "no loaded mod declares the token");
    // The carrier's other component keeps working: ada's join counted.
    assert_eq!(visits(&mut server, entity), [2], "the other mod's count goes on");
    server.step_with(&mut [&mut ada], 40).unwrap();
    assert_eq!(the_carrier(&mut server, "without the game, later").1, first.carrier);
    drop(ada);
    server.shutdown().unwrap();

    // With the game again: everything is back as it was, on the same one carrier.
    let mut server = serve(tmp.path(), true);
    assert!(
        offline(&mut server).is_empty(),
        "nothing offline: {:#?}",
        offline(&mut server)
    );
    assert_eq!(calls(&mut server), first.paused, "the same paused call");
    let ada = join(&mut server);
    assert_eq!(server.block_at(AT).unwrap().as_deref(), Some(WIDGET));
    assert_eq!(bags(&mut server), [(TOKEN.to_string(), 2)]);
    let (entity, carrier) = the_carrier(&mut server, "with the game again");
    assert_eq!(carrier, first.carrier, "the world's own carrier");
    assert_eq!(waiter(&mut server), Some(entity), "the waiter is back on it");
    assert_eq!(
        ints(&support::part(&mut server, entity, WAITER_PUBLIC)),
        [2, 0],
        "its count kept, the second join of ada counted, the call still waiting"
    );
    assert_eq!(visits(&mut server, entity), [3], "every join counted");
    assert_eq!(calls(&mut server), first.paused, "the call goes on waiting");
    let notices = support::notices(&mut server);
    assert!(notices.is_empty(), "{notices:#?}");
    drop(ada);
    server.shutdown().unwrap();
}

#[test]
fn a_purged_mods_things_are_gone_for_good() {
    let tmp = tempfile::tempdir().unwrap();
    let first = first_session(tmp.path());

    // Without the game, an admin asks for the purge: first what it drops, then confirmed.
    let mut server = serve(tmp.path(), false);
    let mut ada = join(&mut server);
    let peer = ada.player_id().expect("ada's id");
    server
        .with_world(move |world| {
            world
                .resource_mut::<manifold_server_state::ConnectionPermission>()
                .set_level(peer, manifold_engine::PermissionLevel::Admin);
        })
        .unwrap();
    let said = ask(
        &mut server,
        &mut ada,
        &format!("/mods purge {GAME}"),
        "confirm",
    );
    assert!(said.contains("1 block type(s) in 1 chunk(s)"), "{said}");
    assert!(pending_purges(&mut server).is_empty(), "asking records nothing");
    let said = ask(
        &mut server,
        &mut ada,
        &format!("/mods purge {GAME} confirm"),
        "is recorded",
    );
    assert!(said.contains("next start"), "{said}");
    assert_eq!(pending_purges(&mut server), [GAME]);
    ask(&mut server, &mut ada, "/mods purge", &format!("{GAME} (asked by ada)"));
    drop(ada);
    server.shutdown().unwrap();

    // The next start, still without the game, sweeps it before anything loads.
    let mut server = serve(tmp.path(), false);
    assert!(
        offline(&mut server).is_empty(),
        "nothing of the game is kept offline: {:#?}",
        offline(&mut server)
    );
    assert!(pending_purges(&mut server).is_empty(), "the purge is done");
    assert_eq!(burns(&mut server), 1, "ada's stack of tokens is destroyed, logged");
    let (entity, carrier) = the_carrier(&mut server, "after the purge");
    assert_eq!(carrier, first.carrier, "the world's own carrier stays");
    assert!(calls(&mut server).is_empty(), "the paused call is gone");
    let ada = join(&mut server);
    assert_eq!(
        server.block_at(AT).unwrap().as_deref(),
        Some("manifold:air"),
        "the widget is air"
    );
    assert!(bags(&mut server).is_empty(), "the tokens are gone");
    assert_eq!(visits(&mut server, entity), [3], "the other mod's count kept");
    drop(ada);
    server.shutdown().unwrap();

    // The game put back starts over: a fresh waiter on the same carrier, nothing of
    // before.
    let mut server = serve(tmp.path(), true);
    assert!(offline(&mut server).is_empty());
    assert!(calls(&mut server).is_empty(), "no call of before");
    let ada = join(&mut server);
    let (entity, carrier) = the_carrier(&mut server, "the game put back");
    assert_eq!(carrier, first.carrier);
    assert_eq!(
        ints(&support::part(&mut server, entity, WAITER_PUBLIC)),
        [1, 0],
        "a fresh waiter: this join is its first"
    );
    assert_eq!(calls(&mut server).len(), 1, "only the fresh waiter's call");
    assert_eq!(server.block_at(AT).unwrap().as_deref(), Some("manifold:air"));
    assert!(bags(&mut server).is_empty());
    let notices = support::notices(&mut server);
    assert!(notices.is_empty(), "{notices:#?}");
    drop(ada);
    server.shutdown().unwrap();
}
