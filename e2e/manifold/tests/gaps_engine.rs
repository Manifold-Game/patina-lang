//! The engine-backed gaps (gaps/engine-backed, 2026-12-04), in a headless Manifold
//! server: the mod `patina-e2e-gaps`, written here, on every player's body, and
//! base-player for its message styles. Ada and Bo join; Ada is put in a party.
//!
//! - M7: Ada's press tells her party (a title, for 3 s), her (a hint) and the world
//!   (the chat): Ada reads all three, Bo the world's alone.
//! - M6: `sync(Party) var rank` reaches Ada, whose party it is, and not Bo; once Bo
//!   joins the party it reaches him too.
//! - C4: `sync(viewers) var seen` reaches Ada once she has the badge's screen open on
//!   her body, and never Bo, who has none.
//! - Areas sent: the press raises an event carrying an `Area` and a `BlockPos`; the
//!   body's ledger hears them and finds the place in the area.
//! - A6: a stack taken from Ada's bag splits (3 of 10), the three split again and
//!   merged back, burned; the seven go back to the bag.

mod support;

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, base_pack_req, base_packs, home, player_pack, write};

const MOD: &str = "patina-e2e-gaps";
const PLAYERS: &str = "patina-e2e-gaps-players";
const PEBBLE: &str = "patina-e2e-gaps:pebble";

const SRC: &str = "// The party: a team kind (data/team_kinds/party.ron).
component Party {
    var made = 0
}

// On every player's body.
component Badge {
    var presses = 0
    sync var told = 0
    sync(viewers) var seen = 0
    sync(Party) var rank = 0
    event claimed(zone: Area, corner: BlockPos)

    on press(@patina-e2e-gaps:go) {
        presses += 1
        seen = 7
        rank = 9
        emit claimed(Area.box(BlockPos(x: 0, y: 0, z: 0), to: BlockPos(x: 4, y: 4, z: 4)), corner: BlockPos(x: 2, y: 3, z: 4))
        for p in entity.players {
            if let t = p.team(Party) {
                t.tell(\"Party time\", as: .title, for: 3s)
            }
            p.tell(\"Just you\", as: .hint)
            p.open_screen(@patina-e2e-gaps:badge, on: entity)
        }
        world.tell(\"Everyone\")
    }

    on press(@patina-e2e-gaps:split) {
        for p in entity.players {
            let s = p.inventory.take(0) ?? return
            let three = s.split(3)
            let one = three.split(1)
            three.merge(one)
            told = three.count * 100 + s.count
            three.burn(\"e2e\")
            p.receive(s)
        }
    }
}

// Hears the badge's event: an area and a place, sent.
component Ledger {
    needs badge: Badge
    var n = 0
    sync var heard = 0

    on badge.claimed(zone: Area, corner: BlockPos) {
        n += 1
        if zone.contains(corner) { heard = corner.z }
    }
}
";

/// A button of the mod, as the test mods declare one.
fn button(key: &str, order: u32) -> String {
    format!(
        "    (
        key: \"{key}\",
        kind: Button,
        scope: Simulation,
        contexts: [],
        defaults: [],
        category: Some(\"interaction\"),
        order: {order},
        sampling: State,
        accumulation: None,
        consume: true,
        a11y: (toggle: false, repeat_to_hold: None),
        remappable: true,
        shares_with: [],
        command: None,
        processors_ron: [],
    ),
"
    )
}

/// The part of a `sync(Party)` var: the kind's type id in 16 hex digits.
fn party_part() -> String {
    let kind = patina_host::fnv1a(format!("{MOD}:party").as_bytes(), patina_host::FNV_OFFSET);
    format!("{MOD}:badge--team-{kind:016x}")
}

struct Rig {
    server: Server,
    ada: Presser,
    bo: Presser,
    ada_body: u64,
    dir: std::path::PathBuf,
    _tmp: tempfile::TempDir,
}

impl Rig {
    fn step(&mut self, n: u32) {
        self.server
            .step_with_pressers(&mut [], &mut [&mut self.ada, &mut self.bo], n)
            .unwrap();
    }

    fn press(&mut self, who: usize, action: &str) {
        let key = format!("{MOD}:{action}");
        if who == 0 {
            self.ada.press(&key).unwrap();
        } else {
            self.bo.press(&key).unwrap();
        }
        self.step(20);
    }

    /// What player `who`'s machine was sent of part `key`: each entity's numbers.
    fn sent_to(&mut self, who: usize, key: &str) -> Vec<Vec<i64>> {
        let client = if who == 0 {
            self.ada.client()
        } else {
            self.bo.client()
        };
        support::sent(&mut self.server, client, key)
            .into_iter()
            .map(|(_, b)| support::ints(&b))
            .collect()
    }

    fn told(&self, who: usize) -> Vec<(Option<String>, String)> {
        let client = if who == 0 {
            self.ada.client()
        } else {
            self.bo.client()
        };
        client
            .messages()
            .iter()
            .map(|m| (m.style.clone(), m.text.clone()))
            .collect()
    }

    fn key(&self, words: &str) -> String {
        support::text_key(&self.dir, MOD, words)
    }

    fn no_problems(&mut self) {
        let problems = support::notices(&mut self.server);
        assert!(problems.is_empty(), "no problem: {problems:#?}");
    }
}

fn rig() -> Rig {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let base = base_packs(&["base-player"]);
    let dir = tmp.path().join(MOD);
    write(
        &dir,
        "mod.toml",
        &format!(
            "[package]
id = \"{MOD}\"
name = \"{MOD}\"
display_name = \"{MOD}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"gaps.component.wasm\"
data_format = 1

[deps]
base-player = \"{}\"

[permissions]
uses = [\"container.access\", \"item.edit\", \"message.send\"]

[assets]
dir = \"assets\"

[runtime]
memory = \"scratch\"
",
            base_pack_req("base-player")
        ),
    );
    write(&dir, "scripts/gaps.pta", SRC);
    write(
        &dir,
        "data/team_kinds/party.ron",
        &format!("(id: \"{MOD}:party\", allied: true, per_player: One)\n"),
    );
    write(
        &dir,
        "data/items/pebble.ron",
        &format!("ItemKind(id: \"{PEBBLE}\", components: {{ \"manifold:max_stack\": 16 }})\n"),
    );
    write(
        &dir,
        "data/declarations/actions.ron",
        &format!(
            "[\n{}{}]\n",
            button(&format!("{MOD}:go"), 10),
            button(&format!("{MOD}:split"), 11)
        ),
    );
    write(
        &dir,
        "assets/ui/screens/badge.ui.ron",
        &format!(
            "UiDocument(format_version: 1, root: Screen(
    title: Literal(\"Badge\"),
    subject: Entity(with: \"{MOD}:badge--public\"),
    close_when_far: false,
    root: Label(text: Literal(\"Badge\")),
))
"
        ),
    );
    Session::open(&dir, &base)
        .build()
        .unwrap_or_else(|e| panic!("the gaps mod builds: {e:#?}"));

    let players = tmp.path().join(PLAYERS);
    let party = party_part();
    player_pack(
        &players,
        PLAYERS,
        &[
            &format!("\"manifold-item:container\": (layout: \"{PLAYERS}:bag\")"),
            &format!("{MOD}:badge"),
            &format!("{MOD}:badge--public"),
            &format!("{MOD}:badge--viewers"),
            &party,
            &format!("{MOD}:ledger"),
            &format!("{MOD}:ledger--public"),
        ],
        true,
    );
    support::players_on_base_player(&players);
    write(
        &players,
        "data/container_layouts/bag.ron",
        &format!(
            r#"ContainerLayout(
    id: "{PLAYERS}:bag",
    hosts: [Entity],
    audience: Owner,
    acl: Entries([
        (principal: Owner, allow: [View, Deposit, Withdraw, Manage]),
        (principal: Node("container.access"), allow: [View, Deposit, Withdraw]),
    ]),
    sections: [ Section(name: "bag", topology: List(9)) ],
)
"#
        ),
    );

    let mut test = ModTest::at(&dir);
    for d in &base {
        test = test.with_dev_mod(d);
    }
    let booted = test.with_dev_mod(&players).boot().expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PLAYERS}:floor")),
        )
        .expect("a development session");
    let opts = || PresserOptions {
        latency_ticks: 2,
        predict_movement: false,
    };
    let mut ada = server.join_presser("ada", opts()).expect("ada joins");
    let mut bo = server.join_presser("bo", opts()).expect("bo joins");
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
    let mut rig = Rig {
        server,
        ada,
        bo,
        ada_body: ada_body.expect("ada's body"),
        dir,
        _tmp: tmp,
    };
    rig.step(20);
    rig
}

#[test]
fn a_team_and_a_player_are_told_in_a_style() {
    let mut r = rig();
    let ada = r.ada.client();
    r.server
        .make_team(&format!("{MOD}:party"), &[ada])
        .expect("a party with ada");
    r.step(4);
    r.press(0, "go");
    r.no_problems();
    let title = Some("base:title".to_string());
    let hint = Some("base:hint".to_string());
    let (party, you, all) = (r.key("Party time"), r.key("Just you"), r.key("Everyone"));
    let ada_told = r.told(0);
    for want in [
        (title, party.clone()),
        (hint, you.clone()),
        (None, all.clone()),
    ] {
        assert!(
            ada_told.contains(&want),
            "ada is told {want:?}: {ada_told:?}"
        );
    }
    let bo_told = r.told(1);
    assert_eq!(bo_told, [(None, all)], "bo hears the world's alone");
    r.server.shutdown().unwrap();
}

#[test]
fn a_party_var_reaches_the_party_and_no_one_else() {
    let mut r = rig();
    let ada = r.ada.client();
    let party = r
        .server
        .make_team(&format!("{MOD}:party"), &[ada])
        .expect("a party with ada");
    r.step(4);
    r.press(0, "go");
    r.no_problems();
    let key = party_part();
    let nine = vec![9];
    assert!(r.sent_to(0, &key).contains(&nine), "ada's party has it");
    assert!(
        !r.sent_to(1, &key).contains(&nine),
        "bo, in no party, doesn't"
    );
    // Bo joins Ada's party: the rank reaches him too.
    let bo_peer = r.bo.player_id().expect("bo joined");
    r.server
        .with_world(move |world| {
            use manifold_server_state::connection_set::ConnectionSet;
            let team = manifold_engine::entity_identity::resolve(world, party).expect("the party");
            let key = world
                .resource::<ConnectionSet>()
                .get(bo_peer)
                .map(|e| e.persistent_uuid.0)
                .expect("bo is connected");
            let tick = world
                .resource::<manifold_server_state::world_time::WorldTime>()
                .tick;
            manifold_engine::teams::join(world, team, key, tick).expect("bo joins the party");
        })
        .unwrap();
    r.step(20);
    assert!(
        r.sent_to(1, &key).contains(&nine),
        "bo in ada's party has it"
    );
    r.server.shutdown().unwrap();
}

#[test]
fn a_viewers_var_reaches_the_player_with_the_screen_open() {
    let mut r = rig();
    let key = format!("{MOD}:badge--viewers");
    assert!(r.sent_to(0, &key).is_empty(), "no screen open yet");
    r.press(0, "go");
    r.no_problems();
    assert_eq!(
        r.sent_to(0, &key),
        [vec![7]],
        "ada has the screen open on her body"
    );
    assert!(r.sent_to(1, &key).is_empty(), "bo has none");
    // The public part reaches both, each body's.
    let public = format!("{MOD}:badge--public");
    assert!(!r.sent_to(1, &public).is_empty(), "bo is sent public parts");
    r.server.shutdown().unwrap();
}

#[test]
fn an_area_crosses_in_an_event() {
    let mut r = rig();
    r.press(0, "go");
    r.no_problems();
    let heard = support::ints(&support::part(
        &mut r.server,
        r.ada_body,
        &format!("{MOD}:ledger--public"),
    ));
    assert_eq!(heard, [4], "the ledger found (2, 3, 4) in the box");
    r.server.shutdown().unwrap();
}

#[test]
fn a_stack_is_split_and_merged_in_a_bag() {
    let mut r = rig();
    r.server
        .with_world(|world| manifold_server_state::items::probe::give(world, "ada", PEBBLE, 10))
        .unwrap()
        .unwrap_or_else(|e| panic!("pebbles for ada: {e}"));
    r.step(20);
    r.press(0, "split");
    r.no_problems();
    let told = support::ints(&support::part(
        &mut r.server,
        r.ada_body,
        &format!("{MOD}:badge--public"),
    ));
    assert_eq!(told, [307], "three split and merged back, seven left");
    let left = r
        .server
        .with_world(|world| {
            manifold_server_state::items::cells::cell_totals(world)
                .get(&format!("item {PEBBLE}"))
                .copied()
                .unwrap_or(0)
        })
        .unwrap();
    let bag: u32 = {
        let body = r.ada_body;
        r.server
            .with_world(move |world| {
                let e = manifold_ecs::Entity::from_bits(body).expect("an entity").0;
                let hecs = world.hecs_ref();
                let c = hecs
                    .get::<&manifold_item::container::HostContainer>(e)
                    .expect("a bag");
                let mut n = 0;
                for section in &c.0.sections {
                    if let manifold_item::container::SectionDataWire::Slots(slots) = &section.data {
                        for (_, st) in slots {
                            if st.kind == PEBBLE {
                                n += st.count;
                            }
                        }
                    }
                }
                n
            })
            .unwrap()
    };
    assert_eq!(bag, 7, "seven back in the bag (cells: {left})");
    r.server.shutdown().unwrap();
}
