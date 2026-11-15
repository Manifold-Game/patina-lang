//! Nothing unused costs a byte (Q15): a mod with no map, request, moment, item call
//! or failure that carries values is byte for byte what it was before rung 10 built
//! them. The nova, the belt and the grapple hold their own pins
//! (`freeze_backend.rs`, `grapple.rs`); these are the coin mod and the towers,
//! measured at the rung's start (`a718f60`: 35,045 and 75,598 bytes) and at its
//! head. The towers are as they were. The coin mod is 6 bytes more, in the reload
//! shape its component carries and in no code: the line for `balance` says it
//! holds coins (` coins`), since a save that removes or renames it is now refused
//! (Q10). That rule is the coin mod's too.
//! Fails without an engine.

mod review_driver_support;
use review_driver_support::{Session, assets, backend, scripts};

fn size(name: &str) -> Option<usize> {
    let backend = backend()?;
    let mut s = Session::new(&backend, name, assets(&[name, "test-patina"]));
    let b = s.save(&scripts(name));
    let linked = b.linked.as_ref().unwrap_or_else(|| {
        panic!("{name} builds: {:?}", b.diagnostics.iter().map(|d| &d.message).collect::<Vec<_>>())
    });
    Some(linked.component.len())
}

#[test]
fn the_coin_mod_and_the_towers_are_as_they_were() {
    let (Some(coin), Some(towers)) = (size("patina-coin"), size("patina-towers")) else {
        return;
    };
    eprintln!("patina-coin {coin}, patina-towers {towers}");
    assert_eq!((coin, towers), (35_051, 75_598));
}
