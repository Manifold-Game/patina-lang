//! A `for` loop's type filter [M8] end to end, in a headless Manifold server: the
//! loop's body runs for the items that carry the filter's components and skips the
//! rest. One mod, written here: every player's body carries `Scout` and `Mark`, never
//! `Absent`; the scout's list holds its own body twice.

mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, player_pack, write};

const MOD: &str = "patina-forfilter";
const PACK: &str = "patina-e2e-forfilter";

const MANIFEST: &str = r#"[package]
id = "patina-forfilter"
name = "patina-forfilter"
display_name = "Patina for-loop filters"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_forfilter.component.wasm"
data_format = 1

[runtime]
memory = "scratch"
"#;

const SCRIPT: &str = r#"type Marked = Entity with Mark

component Mark {
    sync var hits = 0

    pub fn hit() {
        hits += 1
    }
}

component Absent {
    pub var pokes = 0

    pub fn poke() {
        pokes += 1
    }
}

component Scout {
    sync var runs = 0
    sync var marked = 0
    sync var aliased = 0
    sync var absent = 0
    sync var counted = 0
    var seen: [Entity] = []

    on tick {
        if runs > 0 {
            return
        }
        runs += 1
        seen.add(entity)
        seen.add(entity)
        for e: Entity with Mark in seen {
            marked += 1
            e.Mark.hit()
        }
        for e: Marked in seen {
            aliased += 1
            e.Mark.hit()
        }
        for e: Entity with Absent in seen {
            absent += 1
            e.Absent.poke()
        }
        for n: int in [1, 2, 3] {
            counted += n
        }
    }
}
"#;

const PARTS: &[&str] = &[
    "patina-forfilter:scout",
    "patina-forfilter:scout--public",
    "patina-forfilter:mark",
    "patina-forfilter:mark--public",
];

#[test]
fn a_filtered_loop_runs_for_the_items_that_match_and_skips_the_rest() {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    write(&dir, "mod.toml", MANIFEST);
    write(&dir, "scripts/scout.pta", SCRIPT);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, PARTS, true);
    let booted = ModTest::at(&dir)
        .with_dev_mod(&pack)
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.path().join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    for _ in 0..400 {
        if ada.player_id().is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    let player = ada.player_id().expect("joined");
    let body = support::body_of(&mut server, player).expect("ada's body");
    server.step_with(&mut [&mut ada], 60).unwrap();
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "{problems:#?}");

    let got = support::ints(&support::part(
        &mut server,
        body,
        "patina-forfilter:scout--public",
    ));
    let [runs, marked, aliased, absent, counted, ..] = got[..] else {
        panic!("five values: {got:?}");
    };
    assert_eq!(runs, 1);
    assert_eq!(marked, 2, "the body carries Mark: both items match");
    assert_eq!(aliased, 2, "an alias filters as its components");
    assert_eq!(absent, 0, "no item carries Absent: the body never runs");
    assert_eq!(
        counted, 6,
        "a filter of the items' own type passes them all"
    );
    let hits = support::first_int(&mut server, body, "patina-forfilter:mark--public");
    assert_eq!(hits, 4, "the body's Mark was reached through both filters");
    server.shutdown().unwrap();
}
