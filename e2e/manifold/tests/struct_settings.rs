//! A struct setting in a headless Manifold server [the owner's decision, 2026-12-05]:
//! `let rule: Rule = Rule(count: 3, delay: 2s, inner: Inner(level: 7))`, its fields
//! left out at the struct's defaults. The engine takes its declaration (a record of
//! the struct's fields in the component's settings part, its default bytes the
//! value written out) and the world's `Warden` reads it when a player joins.

mod support;

use std::path::Path;

use manifold_mod_test::{ModTest, ServeOptions, Server};
use support::{Session, player_pack};

const MOD: &str = "patina-struct-settings";
const PACK: &str = "patina-struct-settings-pack";
const WARDEN: &str = "patina-struct-settings:warden";
const WARDEN_PUBLIC: &str = "patina-struct-settings:warden--public";

const MOD_TOML: &str = r#"[package]
id = "patina-struct-settings"
name = "patina-struct-settings"
display_name = "Patina struct settings"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_struct_settings.component.wasm"
data_format = 1

[runtime]
memory = "scratch"
"#;

const WORLD_RON: &str = "ScopeComponents(
    id: \"patina-struct-settings:world\",
    scope: World,
    components: [\"patina-struct-settings:warden\"],
)
";

const WARDEN_PTA: &str = "enum Mode { calm, angry }

struct Inner {
    level: int = 2
    tag: string = \"x\"
}

struct Rule {
    count: int
    delay: time = 5s
    loud: bool = false
    mode: Mode = .calm
    inner: Inner
}

component Warden {
    let rule: Rule = Rule(count: 3, delay: 2s, inner: Inner(level: 7))
    let other = Rule(count: 1, mode: .angry, inner: Inner(tag: \"yz\"))
    sync var seen = 0

    on player_joined(player: Player) {
        seen = rule.count + other.count * 10 + rule.inner.level * 100 + other.inner.level * 1000
        if rule.delay == 2s && other.delay == 5s { seen += 10000 }
        if other.mode == .angry && rule.mode == .calm { seen += 100000 }
        if rule.inner.tag == \"x\" && other.inner.tag == \"yz\" { seen += 1000000 }
        if !rule.loud { seen += 10000000 }
    }
}
";

fn serve(dir: &Path, pack: &Path) -> Server {
    let booted = ModTest::at(dir)
        .with_dev_mod(pack)
        .boot()
        .expect("the mods boot");
    booted
        .serve_with(
            ServeOptions::default()
                .development()
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session")
}

/// The entity carrying part `key`.
fn carrier(server: &mut Server, key: &'static str) -> u64 {
    server
        .with_world(move |world| {
            let id = patina_manifold::decls::type_id(key);
            world
                .hecs_ref()
                .query::<&manifold_engine::DynComponents>()
                .iter()
                .find(|(_, c)| c.get_bytes(id).is_some())
                .map(|(e, _)| manifold_ecs::Entity(e).to_bits())
        })
        .unwrap()
        .expect("the part's carrier")
}

#[test]
fn a_struct_setting_is_read_at_its_written_default() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    support::write(&dir, "mod.toml", MOD_TOML);
    support::write(&dir, "data/scope_components/world.ron", WORLD_RON);
    support::write(&dir, "scripts/warden.pta", WARDEN_PTA);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    player_pack(&tmp.path().join(PACK), PACK, &[], true);
    let mut server = serve(&dir, &tmp.path().join(PACK));
    let rate = support::tick_rate(&mut server);
    let mut ada = server.join("ada").expect("ada joins");
    let want = 3 + 10 + 700 + 2000 + 10000 + 100000 + 1000000 + 10000000;
    let mut seen = 0;
    for _ in 0..4 * rate {
        server.step_with(&mut [&mut ada], 1).unwrap();
        let c = carrier(&mut server, WARDEN);
        let b = support::part(&mut server, c, WARDEN_PUBLIC);
        seen = support::int_at(&b, &mut 0);
        if seen == want {
            break;
        }
    }
    assert_eq!(seen, want, "the settings read at their written defaults");
    drop(session);
}
