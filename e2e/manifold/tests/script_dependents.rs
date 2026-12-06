//! A `Script` a dependent's data names in a dependency's struct, called by the
//! dependency's code through the engine (Q1; the owner's decision, 2026-12-05), in a
//! headless Manifold server.
//!
//! Two mods. The library (`patina-e2e-scriptlib`) declares a kind of data, `Rule`,
//! whose `check` is a `Script`, and `Badge`, on every player's body, which asks each
//! rule on a press: `r.check(p)`. The game (`patina-e2e-scriptgame`) depends on it,
//! writes the one rule, naming its own world component's function
//! (`world.Homes.has_pebble`, on the world's carrier), and offers that function for
//! the call. The engine keys the rule's `Script` by the game (`<game>::…`), and the
//! library's call reaches the game's function through `calls.call-script`, given the
//! player, for a `bool`.

mod support;

use manifold_mod_test::{ModTest, Presser, PresserOptions, ServeOptions, Server};
use support::{Session, base_pack_req, base_packs, home, player_pack, write};

const LIB: &str = "patina-e2e-scriptlib";
const GAME: &str = "patina-e2e-scriptgame";
const PLAYERS: &str = "patina-e2e-scriptlib-players";
const PEBBLE: &str = "patina-e2e-scriptgame:pebble";

const LIB_SRC: &str = "pub data Rule in \"rules/\"

pub struct Rule {
    id: string
    check: Script
}

// On every player's body.
component Badge {
    sync var met = 0
    sync var asked = 0

    on press(@patina-e2e-scriptlib:go) {
        asked += 1
        met = 0
        for p in entity.players {
            for r in data.all(Rule) {
                if r.check(p) { met += 1 }
            }
        }
    }
}
";

const GAME_SRC: &str = "// On the world's carrier.
component Homes {
    let pebble = @patina-e2e-scriptgame:pebble

    pub fn has_pebble(player: Player) -> bool => player.inventory.count(pebble) > 0
}
";

struct Rig {
    server: Server,
    ada: Presser,
    ada_body: u64,
    _tmp: tempfile::TempDir,
}

impl Rig {
    fn step(&mut self, n: u32) {
        self.server
            .step_with_pressers(&mut [], &mut [&mut self.ada], n)
            .unwrap();
    }

    fn press(&mut self) {
        self.ada.press(&format!("{LIB}:go")).unwrap();
        self.step(20);
    }

    /// Badge's `met` and `asked` on Ada's body.
    fn badge(&mut self) -> Vec<i64> {
        support::ints(&support::part(
            &mut self.server,
            self.ada_body,
            &format!("{LIB}:badge--public"),
        ))
    }

    fn no_problems(&mut self) {
        let problems = support::notices(&mut self.server);
        assert!(problems.is_empty(), "no problem: {problems:#?}");
    }
}

fn manifest(dir: &std::path::Path, id: &str, deps: &str) {
    write(
        dir,
        "mod.toml",
        &format!(
            "[package]
id = \"{id}\"
name = \"{id}\"
display_name = \"{id}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"script.component.wasm\"
data_format = 1

[deps]
base-player = \"{}\"
{deps}
[permissions]
uses = [\"container.access\"]

[runtime]
memory = \"scratch\"
",
            base_pack_req("base-player")
        ),
    );
}

fn rig() -> Rig {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let base = base_packs(&["base-player"]);
    let lib = tmp.path().join(LIB);
    manifest(&lib, LIB, "");
    write(&lib, "scripts/rules.pta", LIB_SRC);
    write(
        &lib,
        "data/declarations/actions.ron",
        &format!(
            "[
    (
        key: \"{LIB}:go\",
        kind: Button,
        scope: Simulation,
        contexts: [],
        defaults: [],
        category: Some(\"interaction\"),
        order: 10,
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
"
        ),
    );
    Session::open(&lib, &base)
        .build()
        .unwrap_or_else(|e| panic!("the library builds: {e:#?}"));

    let game = tmp.path().join(GAME);
    manifest(&game, GAME, &format!("{LIB} = \"0.1.0\"\n"));
    write(&game, "scripts/homes.pta", GAME_SRC);
    write(
        &game,
        "data/rules/pebble.ron",
        &format!("Rule(id: \"{GAME}:pebble\", check: Script(\"world.Homes.has_pebble\"))\n"),
    );
    write(
        &game,
        "data/scope_components/world.ron",
        &format!(
            "ScopeComponents(
    id: \"{GAME}:world\",
    scope: World,
    components: [\"{GAME}:homes\"],
)
"
        ),
    );
    write(
        &game,
        "data/items/pebble.ron",
        &format!("ItemKind(id: \"{PEBBLE}\", components: {{ \"manifold:max_stack\": 16 }})\n"),
    );
    let mut deps = base.clone();
    deps.push(lib.clone());
    Session::open(&game, &deps)
        .build()
        .unwrap_or_else(|e| panic!("the game builds: {e:#?}"));

    let players = tmp.path().join(PLAYERS);
    player_pack(
        &players,
        PLAYERS,
        &[
            &format!("\"manifold-item:container\": (layout: \"{PLAYERS}:bag\")"),
            &format!("{LIB}:badge"),
            &format!("{LIB}:badge--public"),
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

    let mut test = ModTest::at(&game);
    for d in &base {
        test = test.with_dev_mod(d);
    }
    let booted = test
        .with_dev_mod(&lib)
        .with_dev_mod(&players)
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PLAYERS}:floor")),
        )
        .expect("a development session");
    let mut ada = server
        .join_presser(
            "ada",
            PresserOptions {
                latency_ticks: 2,
                predict_movement: false,
            },
        )
        .expect("ada joins");
    let mut ada_body = None;
    for _ in 0..400 {
        ada_body = ada_body.or_else(|| {
            ada.player_id()
                .and_then(|p| support::body_of(&mut server, p))
        });
        if ada_body.is_some() {
            break;
        }
        server
            .step_with_pressers(&mut [], &mut [&mut ada], 1)
            .unwrap();
    }
    let mut rig = Rig {
        server,
        ada,
        ada_body: ada_body.expect("ada's body"),
        _tmp: tmp,
    };
    rig.step(20);
    rig
}

/// The library's rule, written by the game, calls the game's function: false while
/// Ada has no pebble, true once she has one.
#[test]
fn a_dependencys_rule_calls_its_dependents_script() {
    let mut r = rig();
    r.press();
    r.no_problems();
    assert_eq!(r.badge(), [0, 1], "no pebble: the rule isn't met");
    r.server
        .with_world(|world| manifold_server_state::items::probe::give(world, "ada", PEBBLE, 1))
        .unwrap()
        .unwrap_or_else(|e| panic!("a pebble for ada: {e}"));
    r.step(20);
    r.press();
    r.no_problems();
    assert_eq!(r.badge(), [1, 2], "a pebble: the rule is met");
    r.server.shutdown().unwrap();
}
