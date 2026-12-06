//! Debugging decisions, end to end (proofs-d): a `print` reaches the server's script log
//! with its file and line, a line printed by a run that is then undone still shows,
//! marked undone (A2), and a fault reports the entity the run was about.
//!
//! One mod (`patina-e2e-printer`): a `Printer` that prints each use and fails its
//! second use with a division by zero, after printing (its first divides by one).

mod support;

use manifold_mod_test::{ModTest, ServeOptions, Server};
use support::{Session, home, player_pack, write};

const MOD: &str = "patina-e2e-printer";
const PACK: &str = "patina-e2e-printer-holders";

const SCRIPT: &str = "component Printer {
    sync var uses = 0
    sync var share = 0

    on use(by: Entity) {
        uses += 1
        print(\"use {uses}\")
        let left = 2 - uses
        share = 10 div left
    }
}
";

fn a_mod(dir: &std::path::Path) {
    write(
        dir,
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
wasm = \"{}.component.wasm\"
data_format = 1

[runtime]
memory = \"scratch\"
",
            MOD.replace('-', "_")
        ),
    );
    write(dir, "scripts/main.pta", SCRIPT);
}

/// This mod's script log lines: words, file, line and whether undone.
fn lines(server: &mut Server) -> Vec<(String, String, u32, bool)> {
    server
        .with_world(|world| {
            world
                .resource::<manifold_wasm_host_core::diagnostics::ScriptFeedLog>()
                .logs()
                .filter(|l| l.module.as_str() == MOD)
                .map(|l| {
                    let (path, line) =
                        l.at.as_ref()
                            .map(|a| (a.path.to_string(), a.line))
                            .unwrap_or_default();
                    (l.message.clone(), path, line, l.undone)
                })
                .collect()
        })
        .unwrap()
}

#[test]
fn a_print_says_its_line_an_undone_runs_print_is_marked_and_a_fault_names_its_entity() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    a_mod(&dir);
    Session::open(&dir, &[])
        .build()
        .expect("the printer builds");
    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], false);
    write(
        &players,
        "data/archetypes/rig.ron",
        &format!(
            "Archetype(id: \"{PACK}:rig\", persistence: External,\n    components: {{\n        \"manifold-sim:position\": (),\n        \"{MOD}:printer\": (),\n        \"{MOD}:printer--public\": (),\n    }})\n"
        ),
    );
    let booted = ModTest::at(&dir)
        .with_dev_mod(&players)
        .boot()
        .expect("the mods boot");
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
    server.step_with(&mut [&mut ada], 2).unwrap();

    let print_line = support::line_of(SCRIPT, "print(");
    // The first use prints and keeps its run.
    support::use_entity(&mut server, body, rig);
    server.step_with(&mut [&mut ada], 4).unwrap();
    // The second prints, then divides by zero: the run is undone, its line kept.
    support::use_entity(&mut server, body, rig);
    server.step_with(&mut [&mut ada], 4).unwrap();
    let seen = lines(&mut server);
    assert_eq!(seen.len(), 2, "{seen:#?}");
    assert_eq!(seen[0].0, "use 1");
    assert!(seen[0].1.ends_with("scripts/main.pta"), "{seen:#?}");
    assert_eq!(seen[0].2, print_line, "the print's own line");
    assert!(!seen[0].3, "a kept run's line is not undone");
    assert_eq!(seen[1].0, "use 2");
    assert_eq!(seen[1].2, print_line);
    assert!(seen[1].3, "an undone run's line shows, marked undone");
    // The run was undone: the count is the first use's.
    assert_eq!(
        support::first_int(&mut server, rig, &format!("{MOD}:printer--public")),
        1
    );
    // The fault names the entity the run was about.
    let problems: Vec<_> = support::problems(&mut server)
        .into_iter()
        .filter(|p| p.module.as_str() == MOD)
        .collect();
    assert_eq!(problems.len(), 1, "{problems:#?}");
    let subject = problems[0].subject.as_ref().expect("the run's entity");
    assert_eq!(
        subject.id,
        support::durable(&mut server, rig),
        "{subject:?}"
    );
    server.shutdown().unwrap();
}
