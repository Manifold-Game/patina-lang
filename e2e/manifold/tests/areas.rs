//! An `Area?` and a `BlockPos?` kept in a world component's vars, through a save, a
//! restart and a load, in a headless Manifold server: the test mod
//! `tests/mods/patina-areas`, one world component (`plot.pta`) [B6; areas].
//!
//! The first player to join has the plot make a box and a place from numbers and keep
//! them. The world is saved and the server started again; the next join finds them as
//! they were kept, compares them with `==` and lists the box's cells.

mod support;

use manifold_mod_test::{Client, ModTest, ServeOptions, Server};
use support::{Session, copy_sources, player_pack};

const MOD: &str = "patina-areas";
const PACK: &str = "patina-areas-pack";
const PLOT: &str = "patina-areas:plot";
const PLOT_PUBLIC: &str = "patina-areas:plot--public";

/// Serve the mod built under `tmp`, its world saved under it too, and join a
/// player.
fn serve(tmp: &std::path::Path) -> (Server, Client) {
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
        if ada.player_id().is_some() {
            break;
        }
        server.step_with(&mut [&mut ada], 1).unwrap();
    }
    server.step(40).unwrap();
    (server, ada)
}

/// The world's carrier: the entity carrying the plot.
fn carrier(server: &mut Server) -> u64 {
    server
        .with_world(|world| {
            let id = patina_manifold::decls::type_id(PLOT_PUBLIC);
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

/// The plot's `joins`, `same` and `cells`.
fn plot(server: &mut Server) -> (i64, i64, i64) {
    let carrier = carrier(server);
    let b = support::part(server, carrier, PLOT_PUBLIC);
    let mut at = 0;
    let joins = support::int_at(&b, &mut at);
    let same = support::int_at(&b, &mut at);
    (joins, same, support::int_at(&b, &mut at))
}

/// The plot's kept place and area, as the engine keeps them: whether the place is
/// there and its axes, then whether the area is, its case and its corners.
fn kept(server: &mut Server) -> Vec<i64> {
    let carrier = carrier(server);
    let b = support::part(server, carrier, PLOT);
    let mut at = 0;
    let mut out = Vec::new();
    for count in [3, 7] {
        let there = b[at];
        at += 1;
        out.push(i64::from(there));
        if there == 1 {
            for k in 0..count {
                // The area's case is a plain varint, its corners' axes zigzagged.
                if count == 7 && k == 0 {
                    out.push(support::varint(&b, &mut at) as i64);
                } else {
                    out.push(support::int_at(&b, &mut at));
                }
            }
        }
    }
    out
}

#[test]
fn an_area_and_a_place_kept_in_vars_survive_a_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    copy_sources(MOD, &dir);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the plot compiles: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, &[], true);

    let (mut server, ada) = serve(tmp.path());
    // Made from numbers and kept; the place is the one made.
    assert_eq!(plot(&mut server), (1, 10, 0));
    assert_eq!(
        kept(&mut server),
        [1, 4, 64, -2, 1, 0, 4, 64, -2, 12, 64, 6],
        "the place, then the box, as the engine keeps them"
    );
    assert!(
        support::problems(&mut server).is_empty(),
        "{:#?}",
        support::notices(&mut server)
    );

    // Saved, stopped, started again.
    drop(ada);
    server.shutdown().unwrap();
    let (mut server, _ada) = serve(tmp.path());
    assert_eq!(
        kept(&mut server),
        [1, 4, 64, -2, 1, 0, 4, 64, -2, 12, 64, 6],
        "loaded as they were saved"
    );
    // The join after the load: the area is the box written the other way round, the
    // place the one made, and the box holds 9 × 1 × 9 cells.
    assert_eq!(plot(&mut server), (2, 21, 81));
    let notices = support::notices(&mut server);
    assert!(notices.is_empty(), "{notices:#?}");
    server.shutdown().unwrap();
}
