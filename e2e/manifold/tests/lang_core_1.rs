//! lang-core-1 in a headless Manifold server: what the engine does with two of the
//! batch's features, through a save, an edit and a load.
//!
//! - Optional component vars of plain types, text and a player (dec:226-234) are
//!   the engine's `Option` of their kinds: what a run put in them is saved and
//!   loaded as it was.
//! - A struct's field defaults are its records' element defaults (A4): a field
//!   added with a default to the struct a map var holds starts at that default in
//!   the entries saved before it, not at its kind's zero.
//!
//! The mod is written here: one world component, `Keep`, which fills its vars when
//! a player joins.

mod support;

use manifold_mod_test::{ModTest, ServeOptions, Server};
use support::{Session, player_pack};

const MOD: &str = "patina-core1";
const PACK: &str = "patina-core1-pack";
const KEEP: &str = "patina-core1:keep";

const MOD_TOML: &str = r#"[package]
id = "patina-core1"
name = "patina-core1"
display_name = "Patina lang-core-1"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_core1.component.wasm"
data_format = 1

[runtime]
memory = "scratch"
"#;

const WORLD: &str = r#"ScopeComponents(
    id: "patina-core1:world",
    scope: World,
    components: ["patina-core1:keep"],
)
"#;

/// The first release: the vars, filled when a player joins.
const V1: &str = "struct Offer {
    price: int
}

component Keep {
    var best: int? = none
    var name: string? = none
    var label: text? = none
    var ratio: float? = none
    var flag: bool? = none
    var who: Player? = none
    var offers: [int: Offer] = [:]
    sync var joins = 0

    on player_joined(player: Player) {
        joins += 1
        if joins == 1 {
            best = 42
            name = \"ada\"
            ratio = 0.25
            flag = false
            who = player
            offers[1] = Offer(price: 5)
            offers[2] = Offer(price: 7)
        }
    }
}
";

/// The second: `Offer` has two fields more, each with a default.
fn v2() -> String {
    V1.replace(
        "    price: int\n}",
        "    price: int\n    tries: int = 3\n    shown: bool = true\n}",
    )
}

fn serve(tmp: &std::path::Path) -> (Server, manifold_mod_test::Client) {
    let booted = ModTest::at(tmp.join(MOD))
        .with_dev_mod(tmp.join(PACK))
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    for _ in 0..400 {
        if ada
            .player_id()
            .and_then(|p| support::body_of(&mut server, p))
            .is_some()
        {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    server.step(40).unwrap();
    (server, ada)
}

/// The world's carrier: the entity carrying `Keep`.
fn carrier(server: &mut Server) -> u64 {
    server
        .with_world(|world| {
            let id = patina_manifold::decls::type_id(KEEP);
            let mut found = None;
            for (e, c) in world
                .hecs_ref()
                .query::<&manifold_engine::DynComponents>()
                .iter()
            {
                if c.get_bytes(id).is_some() {
                    found = Some(manifold_ecs::Entity(e).to_bits());
                }
            }
            found
        })
        .unwrap()
        .expect("the world's carrier")
}

/// `Keep`'s server part, read: each optional as `Some`/`None`, and the offers as
/// (key, fields as ints).
#[derive(Debug, PartialEq)]
struct Kept {
    best: Option<i64>,
    name: Option<String>,
    label: Option<String>,
    ratio: Option<f64>,
    flag: Option<bool>,
    who: bool,
    offers: Vec<(i64, Vec<i64>)>,
}

fn kept(server: &mut Server, offer_fields: usize) -> Kept {
    let carrier = carrier(server);
    let b = support::part(server, carrier, KEEP);
    let at = &mut 0;
    let tag = |b: &[u8], at: &mut usize| {
        let t = b[*at];
        *at += 1;
        t == 1
    };
    let text = |b: &[u8], at: &mut usize| {
        let n = support::varint(b, at) as usize;
        let s = String::from_utf8(b[*at..*at + n].to_vec()).unwrap();
        *at += n;
        s
    };
    let best = tag(&b, at).then(|| support::int_at(&b, at));
    let name = tag(&b, at).then(|| text(&b, at));
    let label = tag(&b, at).then(|| text(&b, at));
    let ratio = tag(&b, at).then(|| support::f64_at(&b, at));
    let flag = tag(&b, at).then(|| {
        let v = b[*at] == 1;
        *at += 1;
        v
    });
    let who = tag(&b, at);
    if who {
        support::varint(&b, at);
        support::varint(&b, at);
    }
    let n = support::varint(&b, at);
    let mut offers = Vec::new();
    for _ in 0..n {
        let key = support::int_at(&b, at);
        let mut fields = vec![support::int_at(&b, at)];
        for k in 1..offer_fields {
            // `tries` an int, `shown` a bool.
            if k == 1 {
                fields.push(support::int_at(&b, at));
            } else {
                fields.push(i64::from(b[*at]));
                *at += 1;
            }
        }
        offers.push((key, fields));
    }
    assert_eq!(*at, b.len(), "the whole part read: {b:?}");
    Kept {
        best,
        name,
        label,
        ratio,
        flag,
        who,
        offers,
    }
}

#[test]
fn optional_vars_and_struct_defaults_through_a_save_and_a_load() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    support::write(&dir, "mod.toml", MOD_TOML);
    support::write(&dir, "data/scope_components/world.ron", WORLD);
    support::write(&dir, "scripts/keep.pta", V1);
    let mut session = Session::open(&dir, &[]);
    session
        .release()
        .unwrap_or_else(|e| panic!("the first release compiles: {e:#?}"));
    player_pack(&tmp.path().join(PACK), PACK, &[], true);

    let (mut server, ada) = serve(tmp.path());
    let first = kept(&mut server, 1);
    assert_eq!(
        first,
        Kept {
            best: Some(42),
            name: Some("ada".into()),
            label: None,
            ratio: Some(0.25),
            flag: Some(false),
            who: true,
            offers: vec![(1, vec![5]), (2, vec![7])],
        },
        "what the join put in them"
    );
    assert!(
        support::problems(&mut server).is_empty(),
        "{:#?}",
        support::notices(&mut server)
    );
    drop(ada);
    server.shutdown().unwrap();

    // The second release, built over the first's shape ledger, then loaded from the
    // first's save. Each is published (D09): a release is what the ledger records.
    std::fs::write(dir.join("scripts/keep.pta"), v2()).unwrap();
    session
        .release()
        .unwrap_or_else(|e| panic!("the second release compiles: {e:#?}"));
    let (mut server, _ada) = serve(tmp.path());
    let second = kept(&mut server, 3);
    let notices = support::notices(&mut server);
    assert!(notices.is_empty(), "{notices:#?}");
    assert_eq!(
        second,
        Kept {
            offers: vec![(1, vec![5, 3, 1]), (2, vec![7, 3, 1])],
            ..first
        },
        "the optionals as saved; the entries' new fields at their defaults"
    );
    server.shutdown().unwrap();
}
