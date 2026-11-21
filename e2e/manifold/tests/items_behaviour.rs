//! items-1 in the engine (`specs/items-1.md`): the test mod `tests/mods/patina-items`,
//! a lantern whose behaviour is an item (`item Lantern: Carried`).
//!
//! - a lantern given to a player becomes active in their bag (`Carried`), and its
//!   `on equipped` runs for that stack: its `var` and its `sync var` are written to the
//!   stack's state, in the mod's item components the build declared;
//! - a second lantern given merges into the first by the kind and its other data
//!   (state is no identity), and its vars by their rules: `fuel` by the count-weighted
//!   mean, `lightings` kept; it is the same active item, so nothing runs again.

mod support;

use manifold_mod_test::{ModTest, ServeOptions, Server};
use support::{Session, copy_sources, player_pack, write};

const MOD: &str = "patina-items";
const PLAYERS: &str = "patina-e2e-items";

struct Rig {
    _session: Session,
    server: Server,
    _client: manifold_mod_test::Client,
    _tmp: tempfile::TempDir,
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let mut session = Session::open(&dir, &[]);
    let lantern = session.file("lantern.pta");
    session
        .save("lantern.pta", &lantern)
        .expect("the lantern compiles");
    // The players' body carries a bag: one list section, the owner's.
    let players = tmp.path().join(PLAYERS);
    player_pack(
        &players,
        PLAYERS,
        &[&format!("\"manifold-item:container\": (layout: \"{PLAYERS}:bag\")")],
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
        _client: client,
        _tmp: tmp,
    }
}

/// The bag's stacks: kind, count, and each patch entry's key and save-form bytes.
type Stack = (String, u32, Vec<(String, Vec<u8>)>);

fn bag(server: &mut Server) -> Vec<Stack> {
    server
        .read_world(|world| {
            let hecs = world.hecs_ref();
            let mut out = Vec::new();
            for (_, c) in hecs.query::<&manifold_item::container::HostContainer>().iter() {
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
    server
        .with_world(move |world| {
            manifold_server_state::items::probe::give(world, "Holder", "patina-items:lantern", count)
        })
        .unwrap()
        .expect("the give");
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
    let warnings: Vec<String> = rig
        .server
        .warnings()
        .iter()
        .map(|w| w.message.clone())
        .collect();
    assert!(
        !warnings.iter().any(|w| w.contains("patina-items")),
        "{warnings:?}"
    );
}
