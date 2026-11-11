# Engine end-to-end tests

`tests/counter.rs` compiles the first slice's mod (`tests/mods/patina-counter`) and
runs it in a headless Manifold server through the engine's mod test harness
(`manifold-mod-test`), as an outside mod's tests do: uses count up, an edit reloads
with the count kept, a type error leaves the running code alone, and a fault is a
script problem with its source line.

`tests/door.rs`, `tests/coin.rs` and `tests/koth.rs` do the same for rungs 2 to 4;
`koth.rs` plays the round-based minigame (two players, a reload mid-wait, a reload
that changes what a wait keeps, a cancel) and a race (`wait first`) with its cancels.

It is its own Cargo workspace because it builds the engine, which the compiler's
workspace never does. The engine is the checkout linked at `engine/`
(`tools/link-engine.ps1 <checkout>`); it needs the engine's toolchain
(`rust-toolchain.toml` pins it) and the engine's patched crates (`[patch.crates-io]`).

```sh
cd e2e/manifold
CARGO_BUILD_JOBS=12 CARGO_TARGET_DIR=<a target folder outside the checkout> cargo test -- --nocapture
```

The first build compiles a large part of the engine; later ones are incremental.
