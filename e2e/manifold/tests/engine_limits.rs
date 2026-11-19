//! The engine's limits the compiler checks at build time, copied into the compiler
//! (which links no engine crate): each copy is the engine's own.

/// A motion's values at their largest (P0851).
#[test]
fn the_motion_limit_is_the_engines() {
    assert_eq!(
        patina_sema::items::MOTION_BYTES as usize,
        manifold_player::motion::MAX_MOTION_PARAMS
    );
}

/// The property names a block definition can't take (P0477).
#[test]
fn the_reserved_property_names_are_the_engines() {
    assert_eq!(
        patina_sema::blocks::RESERVED_NAMES,
        manifold_world::block_model::props::RESERVED_NAMES
    );
}
