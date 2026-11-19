# Slice 7: structs and traits, the grapple

The seventh slice takes the grapple of `examples/scripts/08-grapple` (`grapple.pta`)
through the structs-and-traits spike of the architecture: a struct (`Pull`) offering the
host's `Motion` trait, its `step` a plain function the engine runs every movement step on
both machines, started through a shortcut an `extend Motions` block adds
(`entity.motion.pull(...)`), and the last predicted piece, `predicted on
entity.motion.ended`, so a pull is predicted from the press to its end. Two engine pieces
rode along: one set of entity-trace volumes on both machines, and reaction cooldowns
that server code reads and starts, so the server-only baseline staff runs end to end.
This page records the engine changes, how the compiler does each part, the evidence, the
measured costs, the ladder before and after, the calls made, the new gaps and the next
rung.

## 1. The rebase

`origin/next` had not moved since slice 5 (`768e83659`), so `claude/patina-slice` needed
no rebase.

## 2. The engine

All additive: new functions in existing WIT interfaces (`motion.start-until-released`,
`brain.make-noise`, `predicted.cooldown-ready-of`, `predicted.start-cooldown-of`) and
one field appended to a payload (`MotionStepCall.dt`); no wire or declarations-format
change, no registry, default or debt row, no protocol bump. The contract's generated
references (`contract.json`, `host.json`, `docs/reference/contract`, the signature list)
were regenerated through their tests' environment variables.

### One set of entity volumes on both machines

**What was missing.** The server traced rigged characters' hit regions (rewound to where
the player saw them); the player's machine traced other players' boxes and rendered
models. An unrigged body or a player was hit on one machine only, so a predicted trace at
`.entities` could not be trusted (slice 6 aimed its staff at the floor). And the block
half of a trace was two different ray walks, which on a grazing ray found different
cells, and the presser's ray direction differed from the server's in the last bit.

**What changed.** A trace at `.entities` or `.anything` meets the same volumes on both
machines: a character whose model has hit volumes by those volumes (the server rewound,
the presser as it poses them), every other body that moves as a `manifold:player-body`
by that body's box at its feet (`aim::body_hits` on the server,
`reactions::entity_hit` on the presser; not rewound: a box keeps no pose history). The
block half is one function on both machines (`manifold_world::raycast::first_solid_cell`),
and the presser's direction is the server's to the bit (the difference over its length),
so the same cells give the same point. `entity.aim-of` uses the body's box too (before,
a 1 m bound missed a player's head). Tests: `aim::tests` (a body box is hit on the
server), `reactions::trace_tests` (the presser's trace), and the e2e spotter below.

### Reaction cooldowns from server code

**What was missing.** The base Cooldown stands on the engine's reaction cooldowns, which
only a predicted run could read or start: in server code `cooldown-ready` answered true
and `start-cooldown` did nothing, so the baseline staff's recharge never ran.

**What changed.** `predicted.cooldown-ready-of(entity, key)` and
`start-cooldown-of(entity, key, ticks)`. In a predicted run they are the presser's own
(another body fails the run); in server code any body's, counted from its player's next
input tick (the server tick for a body no player controls), applied when the run
commits. The player's machine learns of a server-started cooldown by replication and
predicts against it. Tests: `port::rung7_tests` (server-state) and the e2e baseline staff.

### A motion released with its key; noise; a step's length

`motion.start-until-released(entity, kind, params, max-steps, action)` sets the motion's
release (the action's handle on each machine), so the engine ends it `released` the
first step its player no longer holds the action; in a predicted run it is routed as
`start` is. `brain.make-noise(entity, loudness)` is a hearing stimulus at the entity,
server code only (`predicted = "server"`). `MotionStepCall` gains `dt` (appended; an
older decoder ignores it), so a step can say "the rest of the way in this step".

### Diagnostics

A divergence names a synced write by its var (`a synced write of \`anchor\``), from
`ScriptDecls.parts`, where slice 6 said `field 0`. A client's own script notices print on
its console as each server message is applied, not only when the next feed record
arrives (slice 6's divergence printed 14 s late). A call-out's run is charged its wall
time in the cost ledger (it was 0), so the motion step's row has a time. (Nothing
diverged in this rung's game run, so the earlier print was not seen again in the game.)

### The predicting test client moves

`PresserOptions::predict_movement`: from `Presser::predict_from_now`, each input tick
runs the client's own predicted player loop (the same `manifold-client-state` code the
native client runs, with the motions its timeline holds), and `predicted_at` and
`server_at` read both machines' body positions per input tick; other players' bodies
are mirrored as remote bodies. Test: `crates/manifold-mod-test/tests/presser.rs`
(movement predicted and agreeing).

## 3. The compiler

### Structs

`struct Name: Traits { field: Type [= default] … fn … }`. A struct is interned
(`Ty::Struct`) and carried as its fields' flat values in order, never by reference, so
PIR stays monomorphic and a field read is a slice of the value's locals. A literal labels
every field except where a value is named as its field (`Pull(toward, speed)`), and
defaults fill the rest (P0430 to P0433). A struct's functions read its fields by their
bare names and the whole value as `self`; they are checked and lowered as functions of a
*holder* (`Holder::Struct`), the table every component's functions already belong to,
with the value as a first parameter. They compute only: reading the world or the host
from one is an error at the line (P0440, "`entity` reads the world, and a struct's
function computes only from its values"), and the engine's compute-only mode is the
backstop. A component var may hold a struct or a place that may be missing (`sync var
anchor: Vec3? = none`), saved and synced as an optional record (field kinds `Option` and
`Record`; frame slots of several cells).

Enums whose cases carry values (`enum Step { keep(velocity: Vec3), end(why: MotionEnd)
}`) are built with `.case(values)` where the type is known; a value is its case and every
case's fields side by side. Places (`Vec3`) have `x`, `y`, `z`, `length` and `normal`,
add, take away and scale; `18m/s` is a `speed`, a speed times a time a distance, a
distance over a time a speed. `length` is `f64.sqrt`, which wasm defines exactly, so
both machines agree.

### Traits, with generics only as far as they need

`trait Name { fn sig … }` declares signatures; a struct offering one must have each with
exactly its parameters and result, or the error at the struct names the signature to
write (P0425 missing, P0426 different: "`step` must be exactly as `Motion` says: `fn
step(body: Body, input: StepInput) -> Step`"). A call on a struct value goes straight to
its type's function: static dispatch, no table.

The one generic form is a parameter whose type is a trait (`Motions.start(motion:
Motion, until: Until = .itself)`, the host's). The argument becomes `ToTrait`: the
struct's key (`<mod>:<struct in snake case>`) and its value as postcard bytes, which is
what the host's `motion.start` takes. The backend instantiates per struct where the host
needs it: every struct offering `Motion` is a motion kind (`ScriptDecls.motion_kinds`)
with its own entry, `patina.motion.<Struct>`, which decodes `MotionStepCall` into the
struct, a `Body` and a `StepInput`, calls `<Struct>.step`, and answers
`MotionStepAnswer` (`keep` a velocity, or `end` with the engine's reason, the mod's
cases after the engine's own eight). The engine calls it through `plugin-calls` every
movement step, on the server and in the owner's prediction and replays, so both machines
run the same wasm on the same inputs. A passed struct that doesn't offer the trait is
P0423 ("`start`'s `motion` is a `Motion`, but `Pull` doesn't offer it"). Trait objects
(a trait as a var's, field's or list's type) and a mod's own generic functions are not
built: they are the next rung's.

### `extend`

`extend Motions { pub fn pull(toward: Vec3, speed: speed, until: Until) { start(Pull(toward,
speed), until: until) } }` adds functions to a type of the host's within a mod; inside,
the value is `self` and the type's functions are called bare, outside they are called as
the type's own (`entity.motion.pull(...)`). This is how the base library will write its
shortcuts; the grapple's `Pull` and `pull` stand in as Patina
(`tests/mods/patina-grapple/scripts/pull.pta`).

### Motions, predicted to their end

The host's surface (`crates/patina-manifold/prelude/manifold.pta`) declares `trait
Motion`, `Body`, `StepInput`, `Step`, `MotionEnd`, `Until` and `entity.motion.start`
and `stop`. `until: .released(@action)` starts through `start-until-released`, `.after(t)`
as that many steps at the session's rate, `.itself` only by the motion's own step.
`predicted on entity.motion.ended(why:)` is the motion's end handler, chained by the
engine to the press that started the motion on both machines (trigger `MotionEnded`);
it is the only other predicted trigger (P0839 for a non-predicted one). A motion's start
and stop are `effect` records in the debug section (kind 3 and 4, at the shortcut's
call), so a divergence there names the line.

### The client half of the example

`client component GrappleRope` (`grapple_rope.pta`) parses and checks: client code hears
only `frame`, reads what it needs of a synced var, and draws; changing game state there
is the designed q3. It isn't built: the build says so (P0851, "`GrappleRope` is client
code, which this compiler checks but does not build yet").

### The designed mistakes

`crates/patina-db/tests/grapple.rs`, against each mistake's `.expect.json`:

| Mistake | Line | Token | Message | Help | Fix |
|---|---|---|---|---|---|
| q1 | 18 | `make_noise` | `make_noise` only happens on the server, and this handler is `predicted`: it also runs on the player's machine. | Wrap it in `server { }`, so the player's machine skips it and the server does it once. | Wrap in server { } |
| q2 | 15 | `wait` | `predicted` code can't `wait`. | If the server disagrees, the player's machine must undo it at once. For something over time, use an engine motion or a timer. | Remove the wait |
| q3 | 10 | `anchor` | Client code can only change how things look. | `anchor` is game state: only the server (or predicted code) changes it. To ask the server for something, send a `request` (A7). | (none) |

Word for word, except q3's fix: "Draw the rope" is the example's own, which the
compiler can't know. The q1 and q2 fixes give a grapple that builds. The slice-6
predicted messages took the new wording where they say the same thing (P0835's fix is
now "Wrap in server { }" everywhere, P0830 names `on entity.motion.ended`), and
`crates/patina-db/tests/predicted.rs` follows. Two more designed checks: a step that isn't
as the trait says (P0426, above) and a struct function that reads the world (P0440).

## 4. Rung 7: the done checks

The headless checks are `e2e/manifold/tests/grapple.rs`: the test mod
`tests/mods/patina-grapple` (the example's grapple with the mod's own action and the
base stand-in's sound, the `Pull` stand-in, the Cooldown stand-in, and a `Spotter` for
entity traces) on a test player's body, in a development session, with a predicting
player whose server messages wait 6 ticks (150 ms at 40 Hz) each way and whose machine
predicts its own movement.

### The grapple: fired, travelling and ending, predicted

`a_grapple_is_predicted_pulls_and_ends_in_agreement`: the press shows the anchor, the
recharge and the cue on the presser in the same call, while the server's anchor is still
none. From the next input tick the presser's body moves by its own run of `Pull.step`;
after 40 ticks held it has gone more than half way. The server played the same input
ticks a round trip later, and after each one its body stood where the presser's
prediction had: 41 input ticks compared, the largest difference 0 m (bit-identical), the
same anchor. Let go: the motion ends `released` on both machines, and the chained
`predicted on entity.motion.ended` clears the anchor on the presser at once, a round trip
before the server's answer; the server clears it too, nothing is undone, the 8 ticks
after the release agree, and neither machine records a problem. The server's cost ledger
counts the predicted runs: the press and the motion's end as predicted rows, and the
pull's step as a compute-only call-out with its wall time. Passed.

### A predicted entity trace agrees

`a_spotters_entity_trace_agrees_on_both_machines`: another player stands 5 m ahead; a
predicted `aim.trace(within: 20m, hits: .entities)` meets their body box on the presser
at once (4.7 m, the box's face), and the server's run of the same press meets it at the
same distance; aimed away, neither machine sees anyone. Nothing undone. Passed.

### The baseline frost staff, end to end

`e2e/manifold/tests/frost_baseline.rs`, `the_baseline_staff_end_to_end`: the server-only
`examples/scripts/12-frost-staff/frost_staff.pta`, as written, with the frost stand-ins.
A staff stands in the world; its caster uses it looking at another player 3 m off: the
target is slowed, the caster hastened, the cast sound plays and the recharge starts on
the caster's body (a server-started reaction cooldown); a second use at once is refused
("The staff is still recharging."); a third, a second later, casts again; aimed at
nothing, the staff says so. Passed.

### A live edit to the motion step

`a_live_edit_to_the_motion_step_reaches_both_machines`: one pull at full speed; the
`Pull` stand-in saved with the step at half the speed. The server's motion kind and the
presser's own instance reload (the presser's swapped 170 ms after the save); the next
pull moves half as far a step on both machines, every input tick agrees, and nothing is
undone. Passed.

### The earlier rungs

The e2e suite: `counter.rs`, `door.rs`, `coin.rs` (2), `koth.rs` (2), `fields.rs` (7),
`frost.rs` (3), `frost_baseline.rs` and `grapple.rs` (3): 20 tests, all passed
(`fields.rs` is load-sensitive in parallel with the rest and passes on its own, as in
slice 6). The compiler's own tests pass (`cargo test`; 8 new in `grapple.rs`).

## 5. In the game

The engine's test game (`canary`, built at `local-release` from the engine worktree),
`MANIFOLD_TEST_LAUNCH=1 MANIFOLD_MUTE=1`, a throwaway `MANIFOLD_HOME`, the engine's
development network shim at 150 ms each way (`MANIFOLD_NET_DELAY_MS=150`: the HUD reads
"High ping (325 ms)"), a frame strip ten times a second, and three dev mods: a copy of
`patina-grapple` that `patina watch` rebuilt on every save, `base-standins`, and
`grapple-crew` ([`slice-7/grapple-crew`](slice-7/grapple-crew)), a data pack patching
the canary's crew to carry the grapple, its Cooldown and the Spotter. The startup console
builds a wall of hull plating 22 m ahead (`fill`, 13 by 17 cells); `--mouse-script` raises
the view at it and holds the right mouse button (the grapple's default binding, through
the real input path) for 2.5 s, twice. A driver ([`slice-7/run.py`](slice-7/run.py))
launched the watch and the game, waited for `MANIFOLD_STARTUP=ready`, saved one edit
16 s later (the pull at half its speed), and put the player back at the start before the
second grapple; the console read the server's copy of the grapple and the body's
position every second (`entity get`, itself a round trip). From the log (the excerpt is
[`slice-7/game-log.txt`](slice-7/game-log.txt)):

```text
   5.098 MANIFOLD_STARTUP=ready
  12.147 mouse-script: MouseButton { button: Right, down: true, ... }
  12.490 [console] patina-grapple:grapple--public { anchor=none }        (the frames already move)
  12.490 [console] manifold-sim:position { 0.x=0.500, 0.y=33.000, 0.z=0.500 }
  13.438 [console] patina-grapple:grapple--public { anchor=(x: 0.500, y: 46.346, z: -21.000) }
  13.438 [console] manifold-sim:position { 0.x=0.500, 0.y=41.781, 0.z=-13.646 }
  14.447 [console] manifold-sim:position { 0.x=0.500, 0.y=46.346, 0.z=-20.700 }    (at the hook, held)
  14.646 mouse-script: MouseButton { button: Right, down: false, ... }
  15.454 [console] patina-grapple:grapple--public { anchor=none }        (released: the end handler)
  17.456 [console] manifold-sim:position { 0.x=0.500, 0.y=33.000, 0.z=-20.700 }    (landed)
  20.442 [console] No script problems
  21.283 ## SAVED: the pull at half its speed
  21.352 [patina] patina: built patina-grapple in 26 ms (26 KiB; parsed 1, checked 1 reused 6, lowered 2 reused 5)
  21.812 code watch: reloaded `patina-grapple` (generation 1)
  21.975 mods: reloaded `patina-grapple`'s client code
  29.146 mouse-script: MouseButton { button: Right, down: true, ... }
  30.454 [console] manifold-sim:position { 0.x=0.500, 0.y=37.272, 0.z=-6.382 }     (half as far, 1.3 s in)
  31.454 [console] manifold-sim:position { 0.x=0.500, 0.y=42.018, 0.z=-14.029 }
  31.646 mouse-script: MouseButton { button: Right, down: false, ... }
  32.454 [console] manifold-sim:position { 0.x=0.500, 0.y=45.827, 0.z=-18.425 }    (let go short of the wall)
  35.454 [console] No script problems
  36.452 [console]   patina-grapple · patina-grapple::Grapple.entity.motion.ended (Predicted): 1 calls, 0/0/0, self 0, 26 µs, 0‰
  36.452 [console]   patina-grapple · patina-grapple::Grapple.press@patina-grapple:grapple (Predicted): 1 calls, 0/0/0, self 0, 51 µs, 0‰
  36.452 [console]   patina-grapple · patina-grapple::Pull.step (Pure): 99 calls, 0/0/0, self 0, 901 µs, 0‰
```

The frames, a tenth of a second apart (the first pull in
[`slice-7/grapple-strip.png`](slice-7/grapple-strip.png), frames 80 to 136):

- **The pull starts at once.** Aimed at the wall ([frame 80](slice-7/grapple-1-aimed.png),
  12.1 s); two frames after the press the wall is larger and the ground lower
  (frame 82 in the strip, 12.3 s; [frame 83](slice-7/grapple-2-pulled-at-once.png),
  12.4 s): the player's machine is
  running `Pull.step` itself, while a read of the server sent with the press still found
  the body at the start and no anchor (12.49 s).
- **Travelling and arriving.** [Frame 88](slice-7/grapple-3-mid-pull.png) (12.9 s) is mid
  pull, rising toward the hook near the top of the wall; the server's body, a round trip
  behind, was 16.6 m along at 13.4 s and at the hook (0.3 m off the wall, the body's half
  width) at 14.4 s. From frame 94 on the view ([frame 97](slice-7/grapple-4-hanging-at-the-wall.png))
  is pressed to the plating, the wall's top edge in sight, and stays there while the
  button is held: the pull holds the body at the hook.
- **Let go, and landed.** The motion ends `released`; the end handler clears the anchor
  (none at 15.5 s on the server) and the body falls along the wall to the floor
  ([frame 135](slice-7/grapple-5-after-landing.png), 17.8 s: the HUD reads "Server
  overloaded", below).
- **A live edit reaches the step on both machines.** The save built in 26 ms (one script
  checked, two bodies lowered), and the server and the player's client code reloaded
  within 0.7 s. The second grapple, from the same place at the same hook, pulls at half
  the speed: the server's body was 8.1 m along 1.3 s after the press, against 16.6 m
  in the first pull at the same moment ([frame 270](slice-7/grapple-6-half-speed-mid-pull.png),
  31.7 s, mid pull). Let go at 2.5 s, the body is 2.3 m short of the hook and falls ([frame 300](slice-7/grapple-7-second-landing.png),
  34.7 s). Nothing was undone and no script problem was recorded all session (the
  server's `/scripts problems`, asked before and after the edit).
- **The cost ledger counts the predicted runs.** `/scripts cost` lists the press and
  the motion's end as predicted rows and `Pull.step` as a compute-only call-out, 99
  steps in 901 µs (9 µs a step on the server, at `local-release`). The fuel columns read
  0 for all three in the game (section 9).

**"Server overloaded".** The HUD's indicator showed "Server overloaded (ticks up to 51
ms)" from 16.8 s to 30 s (frames 125 to 260), and "High ping" otherwise. The server's own
log agrees: 47 ticks over the 25 ms budget between 11.3 s (just before the first press) and 21.6 s (the reload)
(`[+24 more ...]` at 16.4 s, `[+21 more ...]` at 21.6 s), each 25 to 57 ms, all in the
`engine` part (the systems), not `mods`. Two more runs bound it:

- **A baseline that moves the player the same way by teleports, with no grapple
  pressed** (same mods, frame strip, latency and edit): 9 ticks over budget all session,
  around startup and the teleports, and the HUD only ever says "High ping".
- **The same grapple run with no simulated latency** (`MANIFOLD_NET_DELAY_MS=0`): 4 ticks
  over budget between the press and the edit, and no indicator at all.

And headless, the server's step returns to its level after a grapple (the e2e rig, a
debug engine: 6.2 ms a step before, 8.2 ms held, 6.0 ms after). So the overload is
neither the guest step (0.9 ms for all 99), nor server state a grapple leaves behind, nor
the noise (the canary has no brains). It appears only with the grapple under latency, in
the singleplayer process where the native client predicts the motion beside the server,
which suggests the client's replays of a predicted motion, deeper the longer the round
trip, competing with the server's systems; it was not traced further (section 9).

## 6. Costs

Measured in the headless tests (the engine at its `dev` profile: guest code is compiled by
Cranelift either way, but the host side is unoptimised, so times are upper bounds) and
by the compiler's own test (`the_cost_of_a_motion_in_code`).

| What | Measured |
|---|---|
| The example's grapple with its `Pull` and Cooldown stand-ins | 22,987 bytes as a component; its core module 12,241 (the test mod, with the Spotter too, 25,785) |
| The motion in code: plain functions | `Pull.step` 379 bytes, `Motions.pull` 115 bytes |
| The motion in code: what is made per struct offering `Motion` (the monomorphised part) | the entry `patina.motion.Pull` 535 bytes; the shared start glue 229 bytes once per mod |
| A second motion (`Glide`, the same step) | +1,374 bytes to the core module: its step 379, its entry 535, its shortcut 115, and the tables. Per motion kind, the instantiated entry is 1.4 times the plain step |
| A motion step, per tick (the server's guest motion kind called as the movement code calls it: the guest call through the mod's instance, the decode, the step, the answer) | about 700 fuel; 28 µs a call over 2,000 calls with the host at `dev`; 9 µs a step in the game (`local-release`, 99 steps in 901 µs) |
| The predicted press and the motion's end on the server (game) | 51 µs and 26 µs |
| The predicted press (headless; the input, `run_live`, the guest call, the journal) | 1.3 to 1.5 ms with the host at `dev` (3,149 fuel); the motion's end handler 2,114 fuel |
| A full build of the grapple mod | 27 to 43 ms (27 ms in the game run); an edit to the step 26 ms (1 script checked, 2 bodies lowered) |
| Save to the presser's new motion step (headless; game) | 170 ms; 0.7 s in the game (the watch polls twice a second) |

A step is a few hundred instructions of guest code; the host's call (the instance's
lock, the decode of `MotionStepCall`, the answer) is most of its time. One body grappling
is one call a tick on each machine; a crowd of grapplers would want the steps batched per
kind, which the engine's call path doesn't do yet (section 9).

## 7. Ladder

| Rung | Before | After |
|---|---|---|
| 1. parses (tree parser) | 12 of 25 | 14 of 25 |
| 2. checks with no errors | 7 of 25 | 9 of 25 |
| 3. mistakes: expected first error | 13 of 34 | 16 of 34 |
| 4. compiles to a component | 7 of 25 | 7 of 25 |

New passes: `08-grapple/grapple.pta` checks, `grapple_rope.pta` parses and checks,
`09-freeze-spell/base__freezable.pta` (a trait) parses and checks, and the grapple's
mistakes `q1`, `q2` and `q3`. The ladder now builds an example that pulls with
`motion.pull` with the `Pull` stand-in, as it does Cooldown and Effects. `grapple.pta`
doesn't count as compiling: its folder holds the rope, which is client code this
compiler checks but does not build (P0851); without the rope it builds, as the link test
shows. Each next failure is a feature ahead: a non-predicted `on press` and trait
objects in the frost nova, blocks in the conveyor, type patterns in `match.pta`, lists,
maps and brushes elsewhere.

## 8. Calls made

Each is in `decisions.md`, tagged "[decided under the owner's delegation, 2026-11-11]":

1. **A struct is its fields' values**, never a reference; its functions read fields bare
   and compute only (an error at the line otherwise; the engine's compute-only mode as the
   backstop).
2. **Enums whose cases carry values** are built with `.case(values)` where the type is
   known; matching on the values comes later.
3. **A component var may be a place or a plain struct that may be missing**, saved and
   synced as an optional record.
4. **An entity trace meets one set of volumes on both machines**: hit volumes where the
   model has them, else the player-body box; the server's answer wins where the machines
   disagree on where things stand. (Replaces slice 6's "aim predicted code at
   `.blocks`".)
5. **Motions**: the host's `trait Motion` and its types; a motion kind is a struct
   offering `Motion`, keyed `<mod>:<struct_in_snake>`, its fields its parameters (at
   most 64 bytes); `.released(@action)`, `.after(time)`, `.itself`; a step's `.end(why)`
   reaches `on entity.motion.ended(why:)` as the engine's own ends do.
6. **`on entity.motion.ended` runs only as a predicted handler** in this compiler.
7. **Places and speeds**: `Vec3`'s members and arithmetic; `18m/s` is a speed.
8. **Reaction cooldowns from server code** are the same engine cooldowns, counted from
   the player's next press.
9. **`make_noise(loudness:)`** is the server's alone.
10. **Trait conformance is exact** (unless the trait gives a default), and a call on a
    struct value is static dispatch.
11. **Generics only as far as traits need**: a trait-typed parameter of a host function,
    instantiated per struct; trait objects and a mod's own generic functions come with
    the freeze spell.
12. **`extend Type { fn … }`** adds functions to a host type or a struct within a mod.

Build choices, recorded in the architecture ("The seventh slice"): holders for structs
and extended types; `ToTrait` as a key and postcard bytes; one motion entry per struct;
frame slots of several cells. The test mod's grapple differs from the example in its
action and its sound's key (section 4).

## 9. New gaps

- **"Server overloaded" under latency with a predicted motion** (engine). In the game at
  150 ms each way, the server's ticks went over budget in the `engine` part for about
  fifteen seconds from the first grapple (section 5); without the latency, or without
  the grapple, they don't, and the headless server's step doesn't stay up. The native
  client's replays of a predicted motion in the same process are the likely cause; it
  needs the scheduler trace (`MANIFOLD_TICK_REPORT_SECS`, which the singleplayer host
  doesn't run) or a dedicated server to pin down.
- **The game's cost ledger shows no fuel** for predicted runs and the motion step (0 in
  every fuel column, the wall time filled); the headless ledger counts it. Not chased.
- **Client code isn't built.** `grapple_rope.pta` checks, but no client component is
  compiled: the rope isn't drawn, and the game shows the anchor only as state. The
  engine's client-component surface (a `frame` event, `draw`, sockets) needs its own
  rung, with the HUD's.
- **The client's divergences aren't in `/scripts problems`.** `/scripts problems` and
  `/scripts cost` are the server's commands: they list the server's problems and
  costs, which include every predicted run the server makes. A player's own machine
  keeps its divergences in its local feed (printed on its console, and the presser's
  `divergences()` in tests); no command lists them. A client-side `/scripts problems`
  (or the server's command merging what clients report) is the engine's to add.
- **Motion steps aren't batched.** One guest call per body per tick per machine; fine
  for a few grapplers, not for a crowd of scripted motions.
- **No matching on an enum's values** (`match step { .keep(v) => … }`): cases with values
  are built, not taken apart. The grapple only builds them.
- **Trait objects, a mod's own generic functions, default trait functions with bodies
  and trait events** are parsed and checked as far as `base__freezable.pta` needs, not
  built.
- **Box traces aren't rewound.** A body hit by its box is traced where the server has it
  now, not where the player saw it; a fast-moving target can be hit on one machine only,
  and the server's answer wins.
- **A struct of more than 64 bytes can't be a motion** (the engine's motion parameters
  limit): its start fails at run time, at the line; the compiler doesn't check it yet.
  (Since 2026-11-19 the checker refuses a motion whose values could take more, P0851.)
- From slice 6, still open: item components, asset settings in predicted runs, a
  non-predicted `on press`, browser clients keeping their old client code at a reload.

## 10. Commits

Engine (`claude/patina-slice`, local, not pushed), on slice 6's `f811f0624`:

- `9398e618f` entity traces: one set of volumes on both machines
- `50d73e7b9` script host: cooldowns from server code, motions released with a key,
  noise, a step's length (the WIT additions and their regenerated references)
- `c77dc3e1d` script diagnostics: a divergence names its var; client notices print at
  once; call-outs' wall time
- `6965a3116` mod test harness: the predicting client predicts its body's movement
- `a98b9d7e5` docs: script-host-predicted round 3

patina-lang (`main`, local): `4b0ba13` (structs, traits, motions, the tests, the
ladder), and the commit with this report, its frames, log and driver.

Affected tests over the engine changes (`--base f811f0624 --no-gpu`, jobs and threads at
12): 132 of 165 crates were selected and 11,047 tests ran, all passed, 68 skipped. After
them, clippy (`-D warnings`, all targets) on the nine changed crates, which also needed
three lint fixes in the harness and two long fn types named in the capability ports from
earlier slices; `cargo check --target wasm32-unknown-unknown` on the changed logic crates
and the browser host shim's own check passed. The WIT changes are new functions and an
appended payload field, so this rung's layer diff adds no registry, default or gate row
(the branch as a whole still carries slice 4's registry, which needs the owner's
label).

## 11. The next rung

**The freeze spell (`examples/scripts/09-freeze-spell`): trait objects across mods.**
`Freezable` is a trait the base library declares and other mods' components offer;
`frost_nova.pta` finds them with `world.all(Freezable)` and calls `freeze` on each,
across mods. That needs what this rung stopped short of: a trait as a value's type (a
list of them), dispatch through a table (the vtable and its code-size cost against this
rung's static calls), default functions and events on a trait, a call into another mod's
component through its trait, and a non-predicted `on press`. It is where the code-size and
dispatch risks of the architecture are, so it should come next, while the grapple's
static form is a baseline to measure against. Matching on an enum's values (`match step`)
is cheap and should ride along.
