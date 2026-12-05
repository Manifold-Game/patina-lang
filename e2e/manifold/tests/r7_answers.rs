//! The owner's answers of 2026-12-05 that only a running engine shows (unit
//! r7/answers), on the game `patina-r7-answers`, built here against base-logic:
//!
//! - `a_game_opens_a_screen_for_each_player_a_zone_holds` (A4): there is no zone
//!   `open_screen`; a hill loops base-logic's `Zone.players()` and opens its screen for
//!   each. The player standing in the zone has it open; the one far off doesn't.
//! - `a_base_packs_cooldown_counts_against_the_game_that_calls_it` (A8): a gate starts
//!   base-logic's `Cooldown` for its user; the body's running cooldown is keyed by the
//!   game, the call chain's first mod, not by base-logic.
//! - `a_screen_shows_an_enum_var_by_its_case_and_values` (A9): a body's clock keeps an
//!   enum whose cases carry values in a `sync var`; the player's machine binds it as its
//!   case's name and its values, through the engine's own resolver.

mod support;

use manifold_mod_test::{ModTest, ServeOptions, Server, Viewer, ViewerOptions};
use manifold_ui_protocol::{BindingPath, BindingValue, BindingValueKind};
use manifold_ui_runtime::binding_resolver_ctx::BindingResolverCtx;
use support::{Session, base_packs, home, player_pack, repo, write};

const GAME: &str = "patina-r7-answers";
const PACK: &str = "patina-r7-answers-things";
const DT: f32 = 1.0 / 60.0;

const SCRIPT: &str = "enum Phase {
    idle
    running(left: int, at: Vec3)
}

// A hill: used, it opens the score screen for each player its zone holds.
component Hill {
    needs zone: Zone
    sync var opened = 0

    on use(user: Player) {
        for p in zone.players() {
            p.open_screen(@patina-r7-answers:score)
            opened += 1
        }
    }
}

// A gate: used, it starts base-logic's cooldown for its user, under its own group.
component Gate {
    needs recharge: Cooldown
    sync var knocks = 0

    on use(user: Player) {
        if recharge.ready_for(user, group: \"knock\") {
            knocks += 1
            recharge.start_for(user, group: \"knock\", for: 60s)
        }
    }
}

// On every body: a phase whose cases carry values, synced to every player.
component Clock {
    sync var phase = Phase.idle

    on start {
        phase = .running(3, at: 2.0 * .up)
    }
}
";

const SCORE: &str = "// The score, about the player reading it.
UiDocument(format_version: 1, root: Screen(
    title: Literal(\"Score\"),
    subject: Me,
    root: Label(text: Literal(\"The score\")),
))
";

struct Rig {
    _session: Session,
    server: Server,
    ada: Viewer,
    bo: Viewer,
    _tmp: tempfile::TempDir,
}

fn rig() -> Rig {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path().join(GAME);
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
wasm = \"patina_r7_answers.component.wasm\"
data_format = 1

[deps]
base-logic = \"^0.5\"

[assets]
dir = \"assets\"

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(&game, "scripts/answers.pta", SCRIPT);
    write(&game, "assets/ui/screens/score.ui.ron", SCORE);
    let base = base_packs(&["base-logic"]);
    let mut session = Session::open(&game, &base);
    session
        .build()
        .unwrap_or_else(|e| panic!("the game builds against base-logic: {e:#?}"));

    let content = repo().join("tests/mods/test-patina");
    let players = tmp.path().join(PACK);
    player_pack(
        &players,
        PACK,
        &["patina-r7-answers:clock", "patina-r7-answers:clock--public"],
        true,
    );
    let archetype = |name: &str, parts: &[&str]| {
        let listed: String = parts
            .iter()
            .map(|p| format!("        \"{p}\": (),\n"))
            .collect();
        write(
            &players,
            &format!("data/archetypes/{name}.ron"),
            &format!(
                "Archetype(id: \"{PACK}:{name}\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"manifold-sim:yaw\": (),
        \"manifold-model:model\": (asset: \"test:props/door\"),
{listed}    }})
"
            ),
        );
    };
    archetype(
        "hill",
        &[
            "base:zone",
            "base:zone--settings",
            "patina-r7-answers:hill",
            "patina-r7-answers:hill--public",
        ],
    );
    archetype(
        "gate",
        &[
            "base:cooldown",
            "base:cooldown--settings",
            "patina-r7-answers:gate",
            "patina-r7-answers:gate--public",
        ],
    );
    write(
        &players,
        "mod.toml",
        &std::fs::read_to_string(players.join("mod.toml"))
            .unwrap()
            .replace(
                "data_format = 1\n",
                "data_format = 1\n\n[deps]\ntest-patina = \"^0.1\"\n",
            ),
    );

    let mut test = ModTest::at(&game);
    for dir in &base {
        test = test.with_dev_mod(dir);
    }
    let booted = test
        .with_dev_mod(&content)
        .with_dev_mod(&players)
        .boot()
        .expect("the game and base-logic boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .with_model_catalog()
                .fill_block(&format!("{PACK}:floor")),
        )
        .expect("a development session");
    let ada = server
        .join_viewer("ada", ViewerOptions { player_model: None })
        .expect("ada joins");
    let bo = server
        .join_viewer("bo", ViewerOptions { player_model: None })
        .expect("bo joins");
    let mut r = Rig {
        _session: session,
        server,
        ada,
        bo,
        _tmp: tmp,
    };
    for _ in 0..400 {
        if r.body_of_ada().is_some() && r.body_of_bo().is_some() {
            break;
        }
        r.run(1);
    }
    r
}

impl Rig {
    /// `n` ticks, each with a frame on both machines after it.
    fn run(&mut self, n: u32) {
        for _ in 0..n {
            self.server
                .step_with_viewers(&mut [], &mut [&mut self.ada, &mut self.bo], 1)
                .unwrap();
            self.ada.frame(DT);
            self.bo.frame(DT);
        }
    }

    fn body_of_ada(&mut self) -> Option<u64> {
        let p = self.ada.player_id()?;
        support::body_of(&mut self.server, p)
    }

    fn body_of_bo(&mut self) -> Option<u64> {
        let p = self.bo.player_id()?;
        support::body_of(&mut self.server, p)
    }

    /// The lasting id of the player connected as `peer`.
    fn uuid(&mut self, peer: u64) -> [u8; 16] {
        self.server
            .with_world(move |world| {
                world
                    .resource::<manifold_server_state::connection_set::ConnectionSet>()
                    .iter()
                    .find(|e| e.player_id == peer)
                    .map(|e| e.persistent_uuid.0)
            })
            .unwrap()
            .expect("connected")
    }

    fn screen_open(&mut self, player: [u8; 16], name: &str) -> bool {
        let key = format!("{GAME}:{name}");
        self.server
            .read_world(move |world| manifold_server_state::screens::is_open(world, player, &key))
            .unwrap()
    }

    /// What a binding of bo's machine reads, through the engine's resolver and the
    /// readers the client installs.
    fn hud(&self, path: &str) -> Option<BindingValue> {
        manifold_client_state::install_hud_readers();
        let parsed = BindingPath::parse(path).expect("parses");
        let binding =
            manifold_ui_runtime::resolver::resolve_with_kind(&parsed, BindingValueKind::F32)
                .unwrap_or_else(|e| panic!("{path}: {e}"));
        BindingResolverCtx::new(self.bo.world()).read(&binding)
    }

    fn no_problems(&mut self) {
        let problems = support::notices(&mut self.server);
        assert!(problems.is_empty(), "no problem: {problems:#?}");
    }
}

#[test]
fn a_game_opens_a_screen_for_each_player_a_zone_holds() {
    let mut r = rig();
    let ada_body = r.body_of_ada().expect("ada's body");
    let bo_body = r.body_of_bo().expect("bo's body");
    let at = support::position(&mut r.server, ada_body);
    // bo stands far off: the zone (3 m) doesn't hold him.
    support::place(&mut r.server, bo_body, at + glam::Vec3::new(40.0, 0.0, 0.0));
    let hill = support::spawn(&mut r.server, &format!("{PACK}:hill"), at);
    r.run(4);
    support::use_entity(&mut r.server, ada_body, hill);
    r.run(4);
    let ada = r.ada.player_id().unwrap();
    let bo = r.bo.player_id().unwrap();
    let (ada, bo) = (r.uuid(ada), r.uuid(bo));
    let opened = support::ints(&support::part(
        &mut r.server,
        hill,
        "patina-r7-answers:hill--public",
    ));
    let (ada_at, bo_at, hill_at) = (
        support::position(&mut r.server, ada_body),
        support::position(&mut r.server, bo_body),
        support::position(&mut r.server, hill),
    );
    let problems = support::notices(&mut r.server);
    eprintln!(
        "opened {opened:?}; ada at {ada_at}, bo at {bo_at}, the hill at {hill_at}; {problems:#?}"
    );
    assert!(r.screen_open(ada, "score"), "ada stands in the zone");
    assert!(!r.screen_open(bo, "score"), "bo is far off");
    assert_eq!(
        support::ints(&support::part(
            &mut r.server,
            hill,
            "patina-r7-answers:hill--public"
        )),
        [1],
        "opened once: for the one player it holds"
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_base_packs_cooldown_counts_against_the_game_that_calls_it() {
    let mut r = rig();
    let body = r.body_of_ada().expect("ada's body");
    let at = support::position(&mut r.server, body);
    let gate = support::spawn(&mut r.server, &format!("{PACK}:gate"), at);
    r.run(4);
    support::use_entity(&mut r.server, body, gate);
    r.run(4);
    assert_eq!(
        support::ints(&support::part(
            &mut r.server,
            gate,
            "patina-r7-answers:gate--public"
        )),
        [1],
        "knocked once"
    );
    // The body's running cooldowns, by owner: the game's, none base-logic's.
    let owners: Vec<u32> = r
        .server
        .with_world(move |world| {
            let e = manifold_ecs::Entity::from_bits(body).unwrap().0;
            world
                .hecs_ref()
                .get::<&manifold_ecs::Tracked<manifold_gameplay::reaction::ReactionCooldowns>>(e)
                .map(|c| c.get().iter().map(|c| c.owner).collect())
                .unwrap_or_default()
        })
        .unwrap();
    let owner_of = |id: &str| manifold_gameplay::reaction::CooldownKey::scoped(id, "x").owner;
    eprintln!(
        "owners {owners:?}; the game's {}, base-logic's {}, base's {}",
        owner_of(GAME),
        owner_of("base-logic"),
        owner_of("base")
    );
    assert_eq!(owners, [owner_of(GAME)], "one cooldown, the game's");
    r.no_problems();
    r.server.shutdown().unwrap();
}

#[test]
fn a_screen_shows_an_enum_var_by_its_case_and_values() {
    let mut r = rig();
    r.run(30);
    let shown = r.hud("me/patina-r7-answers:clock.phase");
    eprintln!("bo's machine shows {shown:?}");
    let Some(BindingValue::Record(fields)) = shown else {
        panic!("a record of its case and values: {shown:?}");
    };
    let field = |name: &str| {
        fields
            .iter()
            .find(|(n, _)| n.as_str() == name)
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| panic!("no `{name}` in {fields:?}"))
    };
    assert_eq!(field("case"), BindingValue::Str("running".into()));
    let left = match field("left") {
        BindingValue::F32(x) => f64::from(x),
        BindingValue::U32(x) => f64::from(x),
        BindingValue::Str(s) => s.parse().unwrap(),
        other => panic!("`left`: {other:?}"),
    };
    assert_eq!(left, 3.0);
    let BindingValue::Record(at) = field("at") else {
        panic!("`at`, a place");
    };
    assert!(
        at.iter().any(|(n, v)| n.as_str() == "y"
            && matches!(v, BindingValue::F32(y) if (*y - 2.0).abs() < 1e-6)),
        "{at:?}"
    );
    r.no_problems();
    r.server.shutdown().unwrap();
}
