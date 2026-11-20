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
`tests/freeze.rs` is rung 8: the freeze spell across mods. The trait is a script of
the base stand-ins (a data pack), the caster `tests/mods/patina-nova` and the offerer
`tests/mods/patina-belt` each depend on the stand-ins and not on each other, and the
nova's server press freezes whatever near it offers the trait, in either mod: the
recharge, the conveyor's thaw and its event, the trait's default, a live edit to an
offerer that reloads its mod alone, a session without the offerer's mod, an offerer
that fails (the cast is undone and the problem is the offerer's), a shipped build
(`--ship`, no names) whose trap and whose run out of fuel still name their lines, two
mods built against different versions of the trait (the engine's notice, by name, on
the server and on the player's machine; neither finds the other; the offerer rebuilt and
reloaded is found, and nothing is said twice), and
what a call costs by its kind, read from the server's cost ledger and held to the
budgets of `docs/slice-8-costs.md` (the test's own profile says which engine it
measured: run it with `--release` for the times that gate).
`tests/towers.rs` is rung 9: the tower defense (`tests/mods/patina-towers`, the example's
three scripts beside Patina stand-ins for the base library's Health, Button and
CoinPurse). The engine's own path follower walks a placed path; a tower shoots on its
timer; twenty timers start apart and keep time; an enemy dies (the bounty pays nobody:
the engine does not say who owns an entity) and one that arrives costs lives; the
waves run, across a save and a restart and across a live edit; a failed shot and a
timer with no interval say so and go on; an entity kept by a paused call and in a var
is the same entity after a restart; a prefab setting is held to what it carries.
`tests/kept.rs` is the test that fails on the compiler before rung 9: one world
component in rung 8's language (`tests/mods/patina-kept`) that keeps an entity across
a `wait` through a save and a restart. `tests/tower_load.rs` is the rung under load:
what each step of a firing costs, the shipped schedule, a hundred towers on one tick
against the engine's limits, and the count at which the shipped schedule meets them
(run it with `--release`, pinned, one test at a time; it pins what the engine does
past its limits today).
`tests/fields.rs` is rung 5: reloads that change the minigame's fields mid-round (a new
synced var, a `was` rename, a type change with `upgrade(old)`, an edit that also changes
what a wait keeps, restarted by `on load`, and an edit the engine refuses), a save and
restart across field changes, and the cost of a reload that migrates 2,000 entities.

`tests/probes_predicted.rs` and `tests/probes_server.rs` run the small components of
`tests/mods/patina-probes`, one finding of the foundation review each (a `server { }`
block's powers on two machines, an optional enum var, a component listed by its base
part, a call chain that comes back, a refused wait, overflow, a handler that waits,
a `match` that takes a case's values apart, and what rung 9 added: each list function,
ranges, `?.` through a component, an event with values).
`tests/reload_rules.rs` pins what the build says of a save (`P0970`, `P0971`, `P0972`)
against what the engine then does with it.
`tests/publish.rs` is rung 15: the examples with predicted or client code (the grapple
with its rope, the frost staff) published by `patina publish` with the engine's own
packer in-process (`cargo_mod::publish::publish_component`, behind the driver's seam;
`tests/publish_support`): the `.mod` carries the shipped component and the summary the
engine derived, which says what the build's `contract.toml` says; the parity gate's
receipt names the component; the server derives a browser artifact and warns of no
missing client artifact; and a presser predicts the grapple and draws its rope from the
published `.mod` installed in a session. It needs Node with the pinned jco and
Playwright's Chromium, as the engine's publish does. `tests/browser_load.rs` loads the
published `.mod`s through the browser client's own delivered-mod path in headless,
muted Chromium (`e2e/browser/load.mjs`), cold and from the cached glue.
`tests/browser_grapple.rs` runs the grapple and its rope in the browser host
(`e2e/browser/grapple.mjs`, through the engine's own test browser): the engine's harness
host with the published mods installed, and headless, muted pages on the no-game page
that join it; one session predicts the press with nothing undone or diverged, another
(pages rendering on SwiftShader, so a model is posed) draws the rope from the presser's
posed hand to the anchor on the presser's page and an observer's, and none after release.
Both are release gates; they need what `e2e/browser/build-bundle.sh` builds from the
linked engine (the no-game web bundle, the harness host and the host game's mods).

`tests/brushes.rs` is rung 16, stage 5: compiled Patina brushes through Enki, the world
editor (`tests/enki_support`): `strata.pta` from the examples and three brushes of the
test's own, built by the driver, which writes the mod's `[[extends]]`. Enki is the
checkout linked at `enki/` beside `engine/` (Enki's integration worktree, its
`.cargo/config.toml` pointing its engine dependencies at the same engine); its component
is built once a run by the linked engine's own cargo-mod, into `target/rung16`. A stroke
is sent as Enki's client half sends one and Enki's replies are read as the player's
client gets them (the engine's E4): a stroke commits once and undoes once, the preview
(Enki's own brush run over the client's kernel) is the stroke at its seed, a fault
refuses with its line, and an over-grant refuses (the engine's E1) while the brush's next
stroke runs. Enki names the engine by git, so the first build resolves that git source
once: fetch it from a local engine checkout that has the revision with
`CARGO_NET_GIT_FETCH_WITH_CLI=true GIT_CONFIG_COUNT=1
GIT_CONFIG_KEY_0=url.<checkout>.insteadOf
GIT_CONFIG_VALUE_0=https://github.com/Manifold-Game/manifold` on that one build.

`tests/support` is shared by all of them: a test mod's sources copied to a temp folder
and built there by the real driver (`patina::driver`, with verify mode on), readers of
engine state (a part's bytes on the server, what a client was sent, the script
problems), and `support::reload`, which waits for a save on this server's own state and
never on the process's log. A test marked `#[ignore = "finding …"]` holds a decided
behaviour the compiler or the engine does not have yet.

It is its own Cargo workspace because it builds the engine, which the compiler's
workspace never does. The engine is the checkout linked at `engine/`
(`tools/link-engine.ps1 <checkout>`); it needs the engine's toolchain
(`rust-toolchain.toml` pins it) and the engine's patched crates (`[patch.crates-io]`).

```sh
cd e2e/manifold
MANIFOLD_HOME=<a fresh temp folder> CARGO_BUILD_JOBS=12 CARGO_TARGET_DIR=<a target folder outside the checkout> cargo test -- --nocapture
```

`MANIFOLD_HOME` is required: a server makes its pack's folders in the Manifold home and
reads `config/` there, so the suite refuses to run without the variable, or with the
player's real Manifold folder as its value. Compile-check with `cargo test --no-run`,
not `cargo check`: a check builds a second set of the engine's artifacts in the target
folder.

This workspace builds with line tables as its only debug info (`[profile.dev]` in
`Cargo.toml`): a failing test's panic and backtrace name file and line, in the tests
and in the engine, and each of the eleven test binaries carries a `.pdb` of about
0.77 GB where full debug info made it 2.1 GB, which was more than eleven links at once
had memory for. To step through the engine in a debugger, build with
`CARGO_PROFILE_DEV_DEBUG=full` (a full rebuild, in a target folder of its own).

The first build compiles a large part of the engine; later ones are incremental.
