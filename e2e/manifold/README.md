# Engine end-to-end tests

`tests/counter.rs` compiles the first slice's mod (`tests/mods/patina-counter`) and
runs it in a headless Manifold server through the engine's mod test harness
(`manifold-mod-test`), as an outside mod's tests do: uses count up, an edit reloads
with the count kept, a type error leaves the running code alone, and a fault is a
script problem with its source line.

`tests/door.rs`, `tests/coin.rs` and `tests/koth.rs` do the same for rungs 2 to 4;
`koth.rs` plays the round-based minigame (two players, a reload mid-wait, a reload
that changes what a wait keeps, a cancel) and a race (`wait first`) with its cancels.
`tests/frost.rs` is rung 6: the predicted frost staff with a predicting client (the
engine's `Presser`) and simulated latency: a cast shown at once and kept, a cast the
server refuses undone (its count, cue and cooldown) with the divergence naming its
line, and a live edit reaching the player's own client instance.
`tests/grapple.rs` is rung 7: the grapple, whose pull is a motion (a struct offering
`Motion`), with a presser that predicts its body's movement too: the pull predicted at
once and matching the server's body after every input tick, ended `released` with the
chained `predicted on entity.motion.ended` on both machines; a predicted entity trace
meeting another player's box alike on both; and a live edit to the motion's step
reaching both machines. `tests/frost_baseline.rs` runs the server-only frost staff as
the example writes it, its Cooldown the engine's reaction cooldown started and read by
server code.
`tests/fields.rs` is rung 5: reloads that change the minigame's fields mid-round (a new
synced var, a `was` rename, a type change with `upgrade(old)`, an edit that also changes
what a wait keeps, restarted by `on load`, and an edit the engine refuses), a save and
restart across field changes, and the cost of a reload that migrates 2,000 entities.

It is its own Cargo workspace because it builds the engine, which the compiler's
workspace never does. The engine is the checkout linked at `engine/`
(`tools/link-engine.ps1 <checkout>`); it needs the engine's toolchain
(`rust-toolchain.toml` pins it) and the engine's patched crates (`[patch.crates-io]`).

```sh
cd e2e/manifold
CARGO_BUILD_JOBS=12 CARGO_TARGET_DIR=<a target folder outside the checkout> cargo test -- --nocapture
```

The first build compiles a large part of the engine; later ones are incremental.
