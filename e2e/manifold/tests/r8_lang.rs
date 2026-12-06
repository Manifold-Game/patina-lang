//! Decisions of unit r8/lang that only a running engine shows, on the game
//! `patina-r8-lang`, written here:
//!
//! - `a_screen_shows_a_var_at_the_case_and_values_it_starts_at` (Q45): a body's clock
//!   keeps a `sync var` of an enum whose cases carry values, starting at
//!   `.running(3, at: …)`; no code sets it. The player's machine binds it as that case's
//!   name and its values, through the engine's own resolver.
//! - `a_place_setting_is_found_in_the_world_by_the_entitys_facing` (A2): a spawner
//!   turned a quarter left finds its place setting (1 m, 2 m, -3 m) in the world with
//!   `entity.world_place(of:)`: 3 m west and 1 m north of its feet, 2 m up, as the
//!   engine's own yaw turns it.

mod support;

use manifold_mod_test::{ModTest, ServeOptions, Server, Viewer, ViewerOptions};
use manifold_ui_protocol::{BindingPath, BindingValue, BindingValueKind};
use manifold_ui_runtime::binding_resolver_ctx::BindingResolverCtx;
use support::{Session, home, player_pack, repo, write};

const GAME: &str = "patina-r8-lang";
const PACK: &str = "patina-r8-lang-things";
const DT: f32 = 1.0 / 60.0;

const SCRIPT: &str = "enum Phase {
    idle
    running(left: int, at: Vec3)
}

// On every body: a phase that starts at a case with its values; no code sets it.
component Clock {
    sync var phase: Phase = .running(3, at: Vec3(x: 0m, y: 2m, z: 0m))
}

// A spawner: used, it finds its place setting in the world, turned by its facing,
// in millimetres.
component Spawner {
    let spawn_at = Vec3(x: 1m, y: 2m, z: -3m)
    var mm = [0, 0, 0]

    on use(by) {
        let p = entity.world_place(of: spawn_at)
        mm = [round(p.x / 1m * 1000.0), round(p.y / 1m * 1000.0), round(p.z / 1m * 1000.0)]
    }
}
";

struct Rig {
    _session: Session,
    server: Server,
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
wasm = \"patina_r8_lang.component.wasm\"
data_format = 1

[runtime]
memory = \"scratch\"
"
        ),
    );
    write(&game, "scripts/lang.pta", SCRIPT);
    let mut session = Session::open(&game, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the game builds: {e:#?}"));

    let content = repo().join("tests/mods/test-patina");
    let things = tmp.path().join(PACK);
    player_pack(
        &things,
        PACK,
        &["patina-r8-lang:clock", "patina-r8-lang:clock--public"],
        true,
    );
    write(
        &things,
        "data/archetypes/spawner.ron",
        &format!(
            "Archetype(id: \"{PACK}:spawner\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"manifold-sim:yaw\": (),
        \"manifold-model:model\": (asset: \"test:props/door\"),
        \"patina-r8-lang:spawner\": (),
    }})
"
        ),
    );
    write(
        &things,
        "mod.toml",
        &std::fs::read_to_string(things.join("mod.toml"))
            .unwrap()
            .replace(
                "data_format = 1\n",
                "data_format = 1\n\n[deps]\ntest-patina = \"^0.1\"\n",
            ),
    );

    let booted = ModTest::at(&game)
        .with_dev_mod(&content)
        .with_dev_mod(&things)
        .boot()
        .expect("the game boots");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .with_model_catalog()
                .fill_block(&format!("{PACK}:floor")),
        )
        .expect("a development session");
    let bo = server
        .join_viewer("bo", ViewerOptions { player_model: None })
        .expect("bo joins");
    let mut r = Rig {
        _session: session,
        server,
        bo,
        _tmp: tmp,
    };
    for _ in 0..400 {
        if r.body().is_some() {
            break;
        }
        r.run(1);
    }
    r
}

impl Rig {
    /// `n` ticks, each with a frame on bo's machine after it.
    fn run(&mut self, n: u32) {
        for _ in 0..n {
            self.server
                .step_with_viewers(&mut [], &mut [&mut self.bo], 1)
                .unwrap();
            self.bo.frame(DT);
        }
    }

    fn body(&mut self) -> Option<u64> {
        let p = self.bo.player_id()?;
        support::body_of(&mut self.server, p)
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

    /// Spawn the spawner at `at`, turned `yaw` radians (left, as the engine turns).
    fn spawner(&mut self, at: glam::Vec3, yaw: f32) -> u64 {
        let archetype = format!("{PACK}:spawner");
        self.server
            .with_world(move |world| {
                let templates = std::sync::Arc::clone(
                    &world
                        .resource::<std::sync::Arc<manifold_engine::archetype::ArchetypeTemplates>>(
                        ),
                );
                let id = templates
                    .id(&archetype)
                    .unwrap_or_else(|| panic!("no archetype `{archetype}`"));
                let params = manifold_engine::archetype::SpawnParams {
                    position: at,
                    yaw,
                    ..Default::default()
                };
                manifold_engine::archetype::spawn_archetype(world, id, params)
                    .expect("it spawns")
                    .to_bits()
            })
            .unwrap()
    }

    fn no_problems(&mut self) {
        let problems = support::notices(&mut self.server);
        assert!(problems.is_empty(), "no problem: {problems:#?}");
    }
}

#[test]
fn a_screen_shows_a_var_at_the_case_and_values_it_starts_at() {
    let mut r = rig();
    r.run(30);
    let shown = r.hud("me/patina-r8-lang:clock.phase");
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

#[test]
fn a_place_setting_is_found_in_the_world_by_the_entitys_facing() {
    let mut r = rig();
    let body = r.body().expect("bo's body");
    let feet = support::position(&mut r.server, body) + glam::Vec3::new(0.0, 0.0, 2.0);
    let spawner = r.spawner(feet, std::f32::consts::FRAC_PI_2);
    r.run(4);
    // Where the engine stood it: its feet, as it reads them.
    let feet = support::position(&mut r.server, spawner);
    support::use_entity(&mut r.server, body, spawner);
    r.run(4);
    let bytes = support::part(&mut r.server, spawner, "patina-r8-lang:spawner");
    let mut at = 0;
    let n = support::varint(&bytes, &mut at);
    let mm: Vec<i64> = (0..n).map(|_| support::int_at(&bytes, &mut at)).collect();
    // A quarter turn left, facing west: its x (east) points north and its z (south)
    // east, so (1, 2, -3) is 3 m west and 1 m north of its feet, 2 m up.
    let want = [
        (f64::from(feet.x) - 3.0) * 1000.0,
        (f64::from(feet.y) + 2.0) * 1000.0,
        (f64::from(feet.z) - 1.0) * 1000.0,
    ];
    assert_eq!(mm.len(), 3, "{mm:?}");
    for (got, want) in mm.iter().zip(want) {
        assert!(
            (*got as f64 - want).abs() <= 2.0,
            "found {mm:?} mm, from feet {feet:?}: want {want:?}"
        );
    }
    r.no_problems();
    r.server.shutdown().unwrap();
}
