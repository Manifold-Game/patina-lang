//! Calls between mods nest at most 32 deep (X4; unit r7/predicted): past that the
//! call is refused and the caller's run fails with a message naming the callee.
//!
//! 34 mods in a line, written here: `patina-e2e-link<i>`'s `Link<i>.down(n)` calls
//! the next mod's `down(n - 1)` until `n` is 0, its component needing the next one's
//! on the same entity. A desk carries all 34. Its first use asks 31, which nests 32
//! calls (to `Link32`); its second asks 32, whose 33rd call (to `Link33`) is refused.

mod support;

use std::path::PathBuf;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, home, ints, player_pack, write};

const LINKS: usize = 34;
const PACK: &str = "patina-e2e-links";

fn id(i: usize) -> String {
    format!("patina-e2e-link{i}")
}

/// Mod `i` in `dir`: its `Link<i>`, needing the next mod's (the last needs none).
fn link(dir: &std::path::Path, i: usize) {
    let deps = if i + 1 < LINKS {
        format!("{} = \"^0.1\"\n", id(i + 1))
    } else {
        String::new()
    };
    write(
        dir,
        "mod.toml",
        &format!(
            "[package]
id = \"{0}\"
name = \"{0}\"
display_name = \"{0}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"link{i}.component.wasm\"
data_format = 1

[deps]
{deps}
[runtime]
memory = \"scratch\"
",
            id(i)
        ),
    );
    let script = if i == 0 {
        // The top: used twice, it asks 31 then 32 calls below it.
        "component Link0 {
    needs next: Link1
    sync var uses = 0
    sync var got = -1

    on use(user: Entity) {
        uses += 1
        let asked = if uses == 1 { 31 } else { 32 }
        got = next.down(asked)
    }
}
"
        .to_string()
    } else if i + 1 < LINKS {
        format!(
            "pub component Link{i} {{
    needs next: Link{}

    pub fn down(n: int) -> int {{
        if n == 0 {{
            return 0
        }}
        return next.down(n - 1) + 1
    }}
}}
",
            i + 1
        )
    } else {
        format!(
            "pub component Link{i} {{
    pub fn down(n: int) -> int {{
        return 0
    }}
}}
"
        )
    };
    write(dir, "scripts/main.pta", &script);
}

#[test]
fn a_call_past_32_deep_is_refused_naming_the_callee() {
    home();
    let tmp = tempfile::tempdir().unwrap();
    let dirs: Vec<PathBuf> = (0..LINKS).map(|i| tmp.path().join(id(i))).collect();
    // Built from the bottom up, each against every mod below it.
    for i in (0..LINKS).rev() {
        link(&dirs[i], i);
        Session::open(&dirs[i], &dirs[i + 1..])
            .build()
            .unwrap_or_else(|e| panic!("link {i} builds: {e:#?}"));
    }
    let players = tmp.path().join(PACK);
    player_pack(&players, PACK, &[], false);
    let mut parts = String::new();
    for i in 0..LINKS {
        parts.push_str(&format!("        \"{}:link{i}\": (),\n", id(i)));
    }
    parts.push_str(&format!("        \"{}:link0--public\": (),\n", id(0)));
    write(
        &players,
        "data/archetypes/desk.ron",
        &format!(
            "Archetype(id: \"{PACK}:desk\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
{parts}    }})
"
        ),
    );
    let mut test = ModTest::at(&dirs[0]);
    for dir in &dirs[1..] {
        test = test.with_dev_mod(dir);
    }
    let booted = test
        .with_dev_mod(&players)
        .boot()
        .expect("the 34 mods boot");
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
    let desk = support::spawn(&mut server, &format!("{PACK}:desk"), at);
    server.step_with(&mut [&mut ada], 2).unwrap();
    let top = format!("{}:link0--public", id(0));

    // 32 calls deep: taken.
    support::use_entity(&mut server, body, desk);
    server.step_with(&mut [&mut ada], 4).unwrap();
    assert_eq!(
        ints(&support::part(&mut server, desk, &top)),
        [1, 31],
        "32 nested calls answer"
    );
    let problems = support::notices(&mut server);
    assert!(problems.is_empty(), "no problem: {problems:#?}");

    // A 33rd: refused, and the use's run fails, naming the function called.
    support::use_entity(&mut server, body, desk);
    server.step_with(&mut [&mut ada], 4).unwrap();
    assert_eq!(
        ints(&support::part(&mut server, desk, &top)),
        [1, 31],
        "the second use's run is undone"
    );
    let problems = support::notices(&mut server);
    eprintln!("{problems:#?}");
    assert!(
        problems
            .iter()
            .any(|p| p.contains("Link33.down") && p.contains("32 deep")),
        "the refusal names the callee: {problems:#?}"
    );
    server.shutdown().unwrap();
}
