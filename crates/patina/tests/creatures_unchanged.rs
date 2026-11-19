//! Nothing unused costs a byte (rung 12, spec section 4): a mod with no hook, no
//! brain call, no `Carrier`, no `given`, no `Container` and no `Outcome` is byte for
//! byte what `main` builds. The test mods are built as `patina build` builds them
//! (their folders, with the mods they depend on given), and each one's component
//! and its shipped form (without the names) are pinned at what `main` (`be904c2`)
//! gives against the same engine. Fails without an engine.

mod review_driver_support;

use std::path::PathBuf;
use std::rc::Rc;

use patina::disk::RealDisk;
use patina::driver::{FixedHost, Session};
use review_driver_support::backend;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Test mod `name`, built with the folders of `with`: its component's bytes and
/// its shipped bytes.
fn built(
    backend: &std::sync::Arc<patina_manifold::Backend>,
    name: &str,
    with: &[&str],
) -> (usize, usize) {
    let mods = root().join("tests/mods");
    let with: Vec<PathBuf> = with.iter().map(|w| mods.join(w)).collect();
    let host = Rc::new(FixedHost::new(std::sync::Arc::clone(backend)));
    let mut s = Session::open(Rc::new(RealDisk), host, &mods.join(name), &with)
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    let out = s
        .build(false, false)
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    assert!(out.built, "{name}: {:#?}", out.diagnostics);
    let component = out.component.expect("a component");
    let shipped = patina_manifold::ship::without_names(&component).expect("it reads back");
    // The payload shapes its declarations claim (v16, D07), to explain a pin that
    // moves with them: each costs 39 bytes and its id's length.
    let claims: Vec<&str> = backend
        .bundle
        .schemas
        .payloads
        .iter()
        .filter(|(_, d)| {
            d.hash
                .as_ref()
                .is_some_and(|h| component.windows(h.len()).any(|w| w == h.as_bytes()))
        })
        .map(|(id, _)| id.as_str())
        .collect();
    eprintln!("claims: {name}: {}", claims.join(", "));
    (component.len(), shipped.len())
}

/// The mods, each with what it depends on.
const MODS: [(&str, &[&str]); 8] = [
    ("patina-nova", &["base-standins"]),
    ("patina-belt", &["base-standins"]),
    ("patina-grapple", &["base-standins"]),
    ("patina-towers", &["test-patina"]),
    ("patina-coin", &["test-patina"]),
    ("patina-auction", &["test-patina"]),
    ("patina-crops", &[]),
    ("patina-beltworks", &["base-standins"]),
];

#[test]
fn mods_without_creatures_are_what_main_builds() {
    let Some(backend) = backend() else { return };
    let got: Vec<(&str, (usize, usize))> = MODS
        .iter()
        .map(|(name, with)| (*name, built(&backend, name, with)))
        .collect();
    for (name, (component, shipped)) in &got {
        eprintln!("bytes: {name}: {component} ({shipped} shipped)");
    }
    assert_eq!(got, MAIN);
}

/// What each builds against the same engine: what `main` (`be904c2`) built, less
/// what the decoder fix of rung 13 (`05d12b8`: a mod walks only the host events it
/// declares) took off every mod that hears one, then E13's direct player lookups
/// (engine `07155eef37`, feature `player_lookup`): nova and belt 31 bytes less (39
/// shipped), coin 16 (24), towers 285 more (104 shipped) and auction 38 (7), since
/// a mod using two lookups now imports two functions where one `players` served
/// both, the trade for lookups constant in the players connected; grapple, crops
/// and beltworks use none. A pin only ratchets down; the two that grew were re-set
/// by the orchestrator, 2026-11-17. Main's: nova 41,081 / 31,691, belt 31,034 /
/// 23,478, grapple 29,408 / 22,151, towers 76,908 / 63,425, coin 36,685 / 27,979,
/// auction 57,767 / 47,050, crops 39,932 / 31,955, beltworks 38,000 / 29,355.
/// From rung 15 a mod that declares no system exports no `plugin-systems`: the
/// grapple, which declares none, 1,026 bytes less (667 shipped; 29,408 / 22,151
/// before), re-pinned downward by the orchestrator, 2026-11-18; the others declare
/// systems and are byte for byte.
/// From engine `8593242cec` (D07) the declarations are v16: they end with the
/// payload shapes a mod was built against, which a mod that claims none writes as
/// an empty list, one byte (each mod one more, component and shipped, than the
/// pins before it). Re-pinned by the batch integration, 2026-11-19.
const MAIN: [(&str, (usize, usize)); 8] = [
    ("patina-nova", (37_147, 28_007)),
    ("patina-belt", (27_099, 19_793)),
    ("patina-grapple", (28_383, 21_485)),
    ("patina-towers", (73_266, 59_869)),
    ("patina-coin", (32_766, 24_309)),
    ("patina-auction", (53_985, 43_473)),
    ("patina-crops", (37_191, 29_331)),
    ("patina-beltworks", (34_300, 25_887)),
];
