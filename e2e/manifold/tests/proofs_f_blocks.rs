//! Decided rules of block definitions that only the engine keeps (decision-proofs, unit
//! r6/proofs-1), on the test mod `tests/mods/patina-proofs-f` given one more block:
//!
//! - `a_property_takes_256_values_at_most`: a property of 256 values boots; one of
//!   257 is refused, in words naming the property and the limit.
//! - `a_type_takes_4096_combinations_at_most`: two properties of 64 values each (4,096
//!   combinations) boot; 64 by 65 (4,160) is refused, in words naming the block and the
//!   limit.

mod proofs_f_rig;
mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use proofs_f_rig::{MOD, PACK};

/// The mod with the block `patina-proofs-f:big` of `properties` (the definition's
/// list's entries), built, booted and served: `Ok` once served, else the engine's
/// words.
fn served_with(properties: &str) -> Result<(), String> {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    support::copy_sources(MOD, &dir);
    support::write(
        &dir,
        "assets/blocks/big.ron",
        &format!(
            "Block(
    name: \"patina-proofs-f:big\",
    is_solid: true,
    render_pass: Opaque,
    textures: All(\"patina-proofs-f:block/big\"),
    properties: [{properties}],
)
"
        ),
    );
    support::write(
        &dir,
        "data/declarations/blocks.ron",
        "[\"blocks/slab.ron\", \"blocks/trowel.ron\", \"blocks/big.ron\"]\n",
    );
    let mut session = support::Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let pack = tmp.path().join(PACK);
    support::player_pack(&pack, PACK, &[], true);
    let booted = ModTest::at(&dir)
        .with_dev_mod(&pack)
        .boot()
        .map_err(|e| format!("{e:?} {e}"))?;
    let server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.path().join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .map_err(|e| format!("{e:?} {e}"))?;
    server.shutdown().unwrap();
    Ok(())
}

#[test]
fn a_property_takes_256_values_at_most() {
    served_with("(name: \"level\", kind: Int(min: 0, max: 255), default: 0)")
        .unwrap_or_else(|e| panic!("256 values boot: {e}"));
    let said = served_with("(name: \"level\", kind: Int(min: 0, max: 256), default: 0)")
        .expect_err("257 values are refused");
    eprintln!("{said}");
    assert!(
        said.contains("property 'level' has 257 values; at most 256"),
        "{said}"
    );
}

#[test]
fn a_type_takes_4096_combinations_at_most() {
    served_with(
        "(name: \"a\", kind: Int(min: 0, max: 63), default: 0),
        (name: \"b\", kind: Int(min: 0, max: 63), default: 0)",
    )
    .unwrap_or_else(|e| panic!("4,096 combinations boot: {e}"));
    let said = served_with(
        "(name: \"a\", kind: Int(min: 0, max: 63), default: 0),
        (name: \"b\", kind: Int(min: 0, max: 64), default: 0)",
    )
    .expect_err("4,160 are refused");
    eprintln!("{said}");
    assert!(
        said.contains("patina-proofs-f:big") && said.contains("4160") && said.contains("4096"),
        "{said}"
    );
}
