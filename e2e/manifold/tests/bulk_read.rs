//! lists-seams S7 end to end: a list function over entities whose closure reads one
//! var of the mod's own component reads it for every entity at once
//! (`read-entity-components`), and gives what reading each would: here right after
//! the same run wrote those vars through calls on the entities, so the read sees the
//! run's own writes.

mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, home, ints, player_pack, write};

const BULK: &str = "patina-e2e-bulk";
const PACK: &str = "patina-e2e-bulk-pack";

#[test]
fn a_bulk_read_gives_what_reading_each_would() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(BULK);
    write(
        &dir,
        "mod.toml",
        &format!(
            "[package]
id = \"{BULK}\"
name = \"{BULK}\"
display_name = \"{BULK}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"{}.component.wasm\"
data_format = 1

[deps]

[runtime]
memory = \"scratch\"
",
            BULK.replace('-', "_")
        ),
    );
    write(
        &dir,
        "scripts/main.pta",
        "component Health {
    sync var current = 10

    pub fn set(to: int) {
        current = to
    }
}

component Probe {
    sync var best = 0
    sync var least = 0
    sync var over = 0
    sync var first = 0
    sync var last = 0
    sync var doubled = 0
    sync var any_big = 0

    on use(user: Entity) {
        let foes = entity.nearby(Health, within: 8m)
        var k = 0
        for f in foes {
            k += 1
            f.Health.set(k * 3)
        }
        if let b = foes.max_by(x => x.Health.current) {
            best = b.Health.current
        }
        if let l = foes.min_by(x => x.Health.current) {
            least = l.Health.current
        }
        over = foes.filter(x => x.Health.current > 5).count
        let sorted = foes.sort_by(x => x.Health.current)
        if let a = sorted.first {
            first = a.Health.current
        }
        if let z = sorted.last {
            last = z.Health.current
        }
        for d in foes.map(x => x.Health.current * 2) {
            doubled += d
        }
        if foes.any(x => x.Health.current > 11) {
            any_big = 1
        }
    }
}
",
    );
    Session::open(&dir, &[]).build().expect("the mod builds");
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, &[], false);
    for (name, parts) in [
        ("foe", ["health", "health--public"]),
        ("rig", ["probe", "probe--public"]),
    ] {
        write(
            &pack,
            &format!("data/archetypes/{name}.ron"),
            &format!(
                "Archetype(id: \"{PACK}:{name}\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{BULK}:{}\": (),
        \"{BULK}:{}\": (),
    }})
",
                parts[0], parts[1]
            ),
        );
    }
    let booted = ModTest::at(&dir)
        .with_dev_mod(&pack)
        .boot()
        .expect("the mod boots");
    let mut server = booted
        .serve_with(ServeOptions::default().development())
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    let mut body = None;
    for _ in 0..400 {
        body = ada
            .player_id()
            .and_then(|p| support::body_of(&mut server, p));
        if body.is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let body = body.expect("ada's body");
    let at = support::position(&mut server, body);
    let rig = support::spawn(&mut server, &format!("{PACK}:rig"), at);
    for i in 0..4 {
        let offset = glam::Vec3::new(1.0 + i as f32, 0.0, 0.0);
        support::spawn(&mut server, &format!("{PACK}:foe"), at + offset);
    }
    server.step_with(&mut [&mut ada], 2).unwrap();

    support::use_entity(&mut server, body, rig);
    server.step_with(&mut [&mut ada], 4).unwrap();
    let probe = ints(&support::part(
        &mut server,
        rig,
        &format!("{BULK}:probe--public"),
    ));
    assert_eq!(
        probe,
        [12, 3, 3, 3, 12, 60, 1],
        "max, min, how many over 5, sorted first and last, the doubled sum, any over 11"
    );
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");
    server.shutdown().unwrap();
}
