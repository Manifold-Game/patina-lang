# Slice 16: the scatter brush

The sixteenth rung builds the ladder's tenth example, 10-scatter-brush: editor code. A
`brush` is compiled to an extender of Enki's `enki:brush` kernel point and runs in the
world editor, never in a player's game; a `gizmo for` checks but isn't compiled.

**What is true at the end, in short.**

- **A `cell` brush and an `on stroke` brush compile** to one `enki:brush` extender, in
  Enki's brush API 1.1, with the brush's settings as its options. `strata.pta` paints
  bands; `scatter_trees.pta` places blueprints a pack ships on a stroke's flat, dry ground.
- **Through Enki** (the e2e, on the slice): a stroke commits as one transaction and
  undoes in one step; Enki's preview of a hover at the stroke's seed is what the stroke
  commits; a fault refuses the stroke with its file and line; a call past its grant
  refuses it (`over-grant`) and the brush's next stroke still commits; ScatterTrees puts
  no tree on water or on a bank past 30°.
- **Costs**: strata's mod is 13,553 bytes shipped (the SDK's brush-strata: 403,670); a
  further brush 488. A target costs 1,101 fuel, under the share a full batch leaves
  (1,951); a full batch fits the grant the driver's fuel hint asks; a hover's preview is
  one call of about 60 µs.
- **Gizmos, lanes and the in-game run: not built or not run** (section 9).

The work is on `rung/16-scatter-brush` (the laptop's `patina-lang-rung16`), rebased onto
main `e590002`, built against the engine slice at `6d2df9a353` (engine groups 1 and 2) and
Enki's integration copy at `790c6c9` (groups 1 to 3). Every build, test and clippy ran
under the lease, each job after the power check; the suite's rebase check ran on the
desktop. Nothing was pushed; neither the engine nor Enki was written to.
`docs/decisions.md` is not edited: the calls made are in section 8.

## 1. The engine

| Ask | What | State |
|---|---|---|
| E1 | an over-grant call is not a throttle: `invoke` answers it `disabled("over-grant")`, a strike, and `budget-exceeded` means only a spent ledger | in the slice (group 1) |
| E2 | kernel cost: `invoke-metered` returns a call's fuel; kernel calls are rows of the cost ledger; a metered kernel instance starts every call as made | in the slice (group 2) |
| E4 | the harness client keeps mod-channel messages (`Server::mod_channel`, `Client::mod_messages_on`) | in the slice (group 1) |
| E8 | `extensions.call-grant(point, mod)`: a call's hint, rows and fuel | in the slice (group 1) |
| E3 | kernel calls on lanes | not in the slice: stage 8 waits |
| E5, E6 | a mod's settings edits for a player; editor code reading its entity on the client | gizmos' rung |
| E7 | editor modules (owner) | not done: a mod's brushes ship in its one component |

## 2. Enki

| Ask | What | State |
|---|---|---|
| K10 | brush API 1.1: the blocks a brush names (tags 1 to 3), `==` by type | `fd51c02` |
| K3 | the hover preview calls at the seed the next stroke sends | `e2880f7` |
| K1, K2 | area brushes (tags 4 to 7: traits, trait sets, the area, placements) and blueprints from mods (`enki:blueprints`) | `8b0d1f1` |
| K4 | an option's step, unit and tooltip (tag 8, `OPTION_INFO`) and the blueprint-list kind | `790c6c9` |
| K5 | batches sized from the extender's fuel hint | in Enki's job, not in the copy |
| K6 | brush batches on lanes (with E3) | stage 8 waits |
| K7 | a stroke's cost in its commit answer | not in the copy |
| K9 | gizmos | gizmos' rung |

## 3. The compiler

- **Syntax and checks** (stages 1 to 3): `brush` and `gizmo for` items; a range as a
  setting's type (`0..100 step 5`), its default on a step; the editor prelude (`edit`,
  `BrushArea`, `Blueprint`, `world.surface_at`, `has_trait`, seeded `random`); s1 to s3
  exact. Each brush and gizmo has its own functions (`2ba5bc4`).
- **A brush's extender** (`patina-manifold/src/brushes.rs`, `brushes/area.rs`; stages 4
  and 7): `describe` lists the brushes with their options (a range a number with its
  ends, a `bool`, an enum's cases, a block, a list of blocks or of blueprints), the blocks
  each names (tag 1), the traits each asks (tag 4) and each option's step, unit and
  tooltip (tag 8); `invoke` runs one batch. An angle's option is in degrees in Tool
  Options and in radians in the code, as `30deg` is; an option a stroke sets is read
  inside its range and on its step. What every brush reads and writes of a call is one
  function each for the mod (`b657c0c`); a brush keeps its own options, constants and
  code.
- **Faults** return from the brush's code at once, and refuse the stroke with
  `patina.fault` and the file, line and reason.
- **The driver** writes the mod's `[[extends]] point = "enki:brush"`, `version = "^1.1"`
  and `fuel = { base = 8032, per_row = 1951 }` in a block of `mod.toml` it keeps
  (`a8c949b`, `0a7b730`); a dependency's blocks and block traits are names a mod's scripts
  use (`4975f09`); the engine's own blocks (`@manifold:air`) are known from its content
  list (`0a29dd8`).

## 4. Corpus edits

- `examples/assets.txt`: the trees are `blueprint`s and `base:liquid` a `trait` (q5);
  `@base:air` became `@manifold:air` (stage 3), then its `block manifold:air` line went,
  the engine's blocks being known from its content list.
- `strata.pta`, s2 and the E3 example: `@manifold:air`. `hinge_gizmo.pta` reads `let at =
  pivot.position`; s3 drags `sets: open`, a var (its expect file and the index); s1's fix
  is "Use edit.set". The E7 example's permission is `enki.use`.

The formatter's corpus test lists `hinge_gizmo.pta` under R1 (five labelled arguments on
one line); the example is left as written.

## 5. The done checks

At `3eaa391`, on the laptop under the lease, each job after the power check:

- `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings`:
  clean.
- The compiler suite: 1,096 passed, 0 failed, 2 ignored.
- The ladder: holds (28 / 27 / 36 / 26).
- The e2e (`e2e/manifold` at `--profile test-fast`, engine `6d2df9a353`, Enki `790c6c9`):
  153 passed, 0 failed, 33 ignored (the release gates, run below); the brush tests 6 of
  6.
- Every rung's release gates (`release-gates.sh`, at release, pinned to CPUs 0-3, the
  lease alone, after the browser bundle): 15 run, 14 held. Rung 16's held at its
  stage 6 measures (a target 1,101 fuel, a full batch 4,640,123, the reference stroke
  2,882,715, the preview 60 µs). Rung 15's `browser_load` failed: the frost staff's
  warm load, median 9,360 µs over its 9,174. A screenshot loop outside the lease
  (Spectacle every 15 to 20 s from 14:40, each 2 to 3 s of CPU) ran through it, and the
  grapple's cold loads reached 115 ms against 86 to 98 in every other run. Rung 16
  publishes the frost at main's size (18,054 B; main's `00a697d` measured 8,615 µs) and
  its IR changes are a brush's only. Rerun alone at prio 10 it held: frost 87,570 /
  8,820 µs, grapple 93,550 / 9,380 µs, one screenshot in its window.

## 6. In the game

Not run.

## 7. Costs

Bytes (`crates/patina-db/tests/brushes_bytes.rs`, shipped, without names; deterministic),
and fuel and time (`e2e/manifold/tests/brushes_load.rs`, a release gate: Enki's brush run
making its own calls on the client's copy of the mod on the game-module sandbox, at
release, pinned to CPUs 0-3, the lease alone); each gated at measured + 10%, rounded down.

| What | Measured | Gate |
|---|---|---|
| a `cell` brush: first use (the extender, the codec) / a further one | 7,562 / 488 B | 8,318 / 536 |
| an `on stroke` brush: first use / a further one | 6,952 / 503 B | 7,647 / 553 |
| an `on stroke` brush beside a `cell` brush | 1,808 B | 1,988 |
| strata's mod / scatter_trees' mod | 13,553 / 13,126 B | 14,908 / 14,438 |
| strata: a call over one target | 7,302 fuel | 8,032 |
| strata: a target | 1,101 fuel | 1,211 |
| strata: a full batch (4,096 targets) | 4,640,123 fuel | 5,104,135 |
| the reference stroke (a radius-8 sphere: 2,553 targets, 1 call, 2,528 cells) | 2,882,715 fuel | 3,170,986 |
| a hover's preview (a radius-5 sphere: 739 targets, 1 call in 1 tick) | 60 to 61 µs | 67 |
| `cell` throughput across 1, 2 and 4 lanes | stage 8 | |

The share, what a target may cost for a full batch to fit the most a call is granted, is
(8,000,000 − base) / 4,096 = 1,951; the gate asserts a target under it. The SDK's
brush-strata measured 4,112 a target at stage 0.

Two costs were found too high and fixed rather than gated: each brush carried its own
copy of the request's codec (a further brush 5,118 bytes before `b657c0c`), and a brush
mod had no fuel hint, so a call was granted the point's floor, 2,068,000, and a full batch
of strata ran out (`0a7b730`).

## 8. The calls made (for `docs/decisions.md`)

1. **The engine's own block keys** (`@manifold:air`, `@manifold:unknown`) are known to the
   compiler from the engine's content list: a mod names them with no `assets.txt` line
   (the orchestrator's decision, 2026-11-19).
2. **An angle's option is in degrees in Tool Options** (unit `°`) and turned back as the
   checker reads `30deg`; a distance shows `m`, a time `s`. An `Int` or `Float` option a
   stroke sets is read inside its range and on the nearest step that is inside: Enki
   keeps a typed value as typed.
3. **The fuel hint**: a call's measured base and a tenth, and per row the share. A brush
   past the share is its code's defect (q8), never a hint to raise.
4. **A dependency's blocks and block traits** are what a mod names, as any asset its data
   declares; **a blueprint another mod ships** is named in `assets.txt` (the compiler
   doesn't read a provider's `enki:blueprints` file list).
5. **`hinge_gizmo.pta` is listed R1** in the formatter's corpus test; the example is left
   as written.

## 9. Not built, not run, not verified

- **Stage 8** (`cell` throughput across lanes): waits for E3 and K6.
- **Gizmos** check, and are left out of the component (P0956): their rung (E5, E6, K9).
- **The in-game run** and **the browser** (no kernel executor there): not run.
- **K5**: Enki's batches sized from the hint are not in the copy; the hint is written for
  it, and the gates hold under today's batches (4,096 targets).
- **The desktop** ran the compiler suite at `dbd13fc` only; the e2e ran on the laptop.
- Stage 0's probe and its builds are removed (`~/patina-logs/r16-probe*`, `r16-enki*`,
  about 17 GB); its logs (`r16-s0-*.log`) are kept.
