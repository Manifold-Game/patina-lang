# Slice 14: the grapple rope

The fourteenth rung of the ladder: client code. One example, `examples/scripts/08-grapple`:
the grapple (rung 8's, server and predicted code) and its rope, a `client component`
(`GrappleRope`) whose `on frame` draws a rope from the holder's hand to the anchor on every
machine that sees the holder. Three mistakes: q1 to q3.

**What is true at the end, in short.**

- **The rope checks, compiles, links and runs against the engine** as written, in one module
  with the grapple: the presser's machine draws its own rope while the hook is held, an
  observer's draws it and stops when the holder leaves its view, `sag` edited as a setting
  reaches the observer's drawing, the server runs no client code, and an edit to `on frame`
  reloads on both machines, the observer drawing the edit (a reload that gives the mod its
  first frame code draws from the next frame).
- **What the example doesn't use is built too**: `dt`, `me`, `draw.line` and `draw.ring`,
  a socket used as a value, client `var`s (kept per entity on each machine, untouched by a
  failed predicted run) and a fault in `on frame` reported as a problem with its line,
  contained to that entity's frame.
- **The mistakes**: q1 to q3 give their first error's line, token and message exactly; q3's
  fix differs from its `.expect.json`, as decided (the wording is the author's).
- **End to end** (section 4): all 12 tests of `e2e/manifold/tests/rope.rs` pass, the
  presser's drawing after a code reload among them once the engine fixed D5, a defect of the
  harness's presser.
- **Nothing unused costs a byte:** every pinned mod is byte for byte what it was.
- **Bytes** are gated (section 6). **Fuel and time** a frame at 1, 10 and 100 ropes in view
  are gated, and a further rope's fuel is flat (section 7).
- **The browser: not built** (its own rung, next). **The in-game run: not run.**

The work is on `rung/14-grapple-rope` (the laptop's `patina-lang-rung8`), built against the
engine at `07155eef37` (stage 0 to stage 5), `181fd3a867` (group 1: E3, E1, D3),
`0b2dfc901f` (group 2: E2, E4), `d87f2c4584` (group 3: E5, E8), `58f1705998` (group 4:
E7, D4), `44c802c4dd` (group 5: the engine's costs gated) and `583b1dac54` (D5, the costs
re-gated at full power; the final head, `contract_hash` `4e587d9416795a03`). Every build, test and clippy
ran on the laptop under the lease; nothing was pushed; the engine checkout was never written
to. `docs/decisions.md` is not edited: the calls made are in section 9.

## 1. The engine

| Ask | What | State |
|---|---|---|
| E1 | a harness client that sees and draws (`Server::join_viewer`, `Viewer::frame`, `shapes`) | merged (`181fd3a867`) |
| E2 | the frame walk follows a code reload (D2: it re-solved only when the module count changed) | merged (`0b2dfc901f`) |
| E3 | client code's surface rows (`draw-frame`, `frame-of`, `add-shake`, the bridged resources and their schemas; a socket is a model name) | merged (`181fd3a867`) |
| E4 | the local player (`manifold:local_player`) | merged (`0b2dfc901f`) |
| E5 | client systems write their mod's client-only components | merged (`d87f2c4584`; its three promises tested in `58f1705998`) |
| E7 | a mod's frame shapes add up within a frame (D1: a second `draw-frame` erased the first) | merged (`58f1705998`) |
| E8 | `diagnostics.report`: a problem without failing the run | merged (`d87f2c4584`) |
| D3 | the local player's body answered its sockets from its rest pose, not the pose drawn (found by the engine session) | merged (`181fd3a867`) |
| D4 | the presser held none of its body's spawn parts with empty bytes (found here: the rope's marker part) | merged (`58f1705998`) |
| D5 | a presser that doesn't predict movement never ended a predicted motion or took the server's `ActiveMotion` (found here, after a reload; triaged by the orchestrator) | merged (`f040ae7b0e`, in `583b1dac54`) |

E6 (packing a prebuilt component for the browser) belongs to the browser rung.

## 2. The compiler

- **Client components** [P6]: `client component` with `needs`, settings and `on frame` (with
  `dt: time` or without), in the same module as the mod's server and predicted code: the
  component's `client` manifest section holds one `ClientFrame` system, `patina_frame`,
  which runs every client component of the mod in source order over the entities that
  carry it.
- **Where it is**: placed like any component (the e2e places it by archetype); its parts are a
  replicated empty marker (`<mod>:<c>`), its replicated settings, and, if it has vars, a
  client-only part (`<mod>:<c>--client`, E5) the frame run writes back alone.
- **What it reads and refuses**: its settings, the `sync` vars of what it needs (read from the
  frame table, E1's read-only bridge), `entity`, `dt` and `me`; refused, each at its line:
  the server's host calls and code, other entities, `emit`, `start`, `wait`, amounts, adding a
  component (P0854), a need's `sync(owner)`/`sync(viewers)` var (P0855) or server-only var
  (P0856), a `sync var` of its own (P0857), a server component that needs a client one
  (P0858), and outside client code `me` (P0859) and drawing (P0860). P0851 is gone.
- **Drawing**: `draw.rope`, `draw.line`, `draw.ring`, each encoded as the engine's
  `FrameShape` (postcard, from the published schema) into one buffer, sent by one
  `world-overlay#draw-frame` a frame. Encoders exist only for the ends a mod uses: an end
  written `entity.socket(@k)` is `FramePoint::Socket` (the engine finds the socket when it
  draws); a socket used as a value asks `model-pose#frame-of` (the socket, else the root,
  else the origin). A shape with a value that isn't finite is left out, and so is any past
  2,048 a frame.
- **`me`** (E4): the player at this machine, from `manifold:local_player`; before the body
  spawns, reading it ends that entity's frame. On a client an entity's id is this machine's
  handle, so `entity == me` holds for one's own body.
- **A fault in `on frame`** (E8): reported with its line (`diagnostics.report`), that
  entity's shapes and var changes for the frame dropped, the run carrying on with the next
  entity. No strike; the trapping fault and its import are dropped from a mod in which only
  client code could fault.
- **Reload**: a saved edit of client code reloads both halves as one module (E2); a reload
  that gives the mod its first frame code draws from the next frame.

## 3. Corpus edits

None: `grapple.pta`, `grapple_rope.pta` and the mistakes are as written. The e2e stand-ins'
`tests/mods/base-standins/assets.txt` gains `socket base:hand_r` (the base library's
humanoid model's right hand).

## 4. The done checks

The rung's full run (the whole e2e suite at `test-fast`, then every release gate) is
`patina-verify … full`, run by the orchestrator. At `e07bb35` its e2e suite read 142 passed,
3 failed, 25 ignored: the three were `rope_stage0.rs`'s, whose probe mod was built by hand
and isn't in a clean checkout. The probe is removed since (below); the run's other results
are the orchestrator's to report. What this session ran, the lease alone each time:

- **At `628271f`**: fmt clean (the workspace and `e2e/manifold`); **the compiler suite** 915
  passed, 0 failed, 0 ignored; **the ladder** holds (25 / 24 / 33 / 24); **clippy** clean over
  the workspace. (That run went on into the whole e2e suite at dev and was stopped there,
  the owner's speed changes having made it redundant.)
- **The verification-speed change** (`91e4a4f`, the owner's ask: the e2e suite at
  `test-fast`; the load and cost tests `#[ignore]`d there and run at release by
  `e2e/manifold/release-gates.sh`, their one list): the e2e targets it touched and rung
  14's at `test-fast` (the nine files with gates, `rope.rs`, `rope_stage0.rs`): 32 passed,
  0 failed, 25 ignored (the 24 gates and section 10's presser test). `rope.rs` ran in 6 s
  there, against 476 s at dev, both with the laptop's cores locked at about 600 MHz (see
  section 7): the ratio holds, not the seconds. E2e clippy clean.
- **Rung 14's release gate** (`rope_load.rs`) at `86d834c`, pinned: every gate holds
  (section 7); and again through `release-gates.sh rope_load` with the speed change, every
  gate holding (fuel the same; the frame at 100 ropes 1,366 µs, under the lock).
- **`rope.rs`** at `57dba5e` (dev): 11 passed, 1 ignored; with the fault test's line
  assertion (`628271f`), at `test-fast` above. **At the final head**, on `583b1dac54`, alone
  at `test-fast` with the presser test un-ignored (D5): 12 passed, 0
  failed, 0 ignored (power-check OK, the lease alone).

End to end, `rope.rs` (dev and `test-fast`): the presser draws its own rope, with the setting's sag, from its
body to the anchor while the hook is held, and none after letting go (its machine draws no
model of its own body, so the socket is the body's root, D3); an observer draws the
presser's rope to the anchor and stops once the presser is out of its view; `sag` edited as
a setting reaches the observer's drawing; a body with the grapple and no rope draws none;
the server's frame runs no client code; an edit to `on frame` reloads on both machines, and
the observer draws the edit, and the presser its own (after D5); a reload that gives the
mod its first frame code draws; `me` on
the observer's machine is its own body (a line drawn at `me`'s body, and only there); a
client var counts frames per entity, and starts again for an entity that comes back into
view; a client var is untouched by a failed predicted run (a press whose predicted code
divides by zero); a fault in one entity's `on frame` is a problem in that machine's log
with its reason and line (`scripts/faulty.pta:7:17`), and the other entities draw.

Stage 0 (`ce2a6f9`): a skeleton client component in the Rust SDK
(`probe-mods/rope-skeleton`, `rope_stage0.rs`), through the engine's client path natively,
and through the browser publish gate (jco 1.25.2, fetched with the owner's approval). It
printed and gated nothing, and needed its mod built by hand; with its findings settled (D1
is E7, D2 is E2, and the viewer tests and `rope.rs` cover the rest) it is removed, as rung
12 set for a stage 0 probe.

## 5. In the game

Not run.

## 6. Costs: bytes

Shipped bytes (a component without its names), measured in
`crates/patina-db/tests/rope_bytes.rs`, each gated at measured + 10%, rounded down.

| What | First use | A further use | Spec's guess (first / further) |
|---|---|---|---|
| The client half (a client component, its `on frame`) | 1,715 | 567 | 2,000–4,000 / 300–800 |
| `draw.rope` | 407 | 28 | 300–700 / 60–150 |
| `draw.line` | 356 | 19 | 150–400 / 50–120 |
| `draw.ring` | 405 | 28 | 150–400 / 50–120 |
| `entity.socket` as a rope's end (over a place) | 40 | −4 | 40–100 / 30–60 |
| `entity.socket` as a value | 879 | 31 | 300–600 / 40–80 |
| `dt` | 374 | | 150–300 |
| **The grapple's mod with its rope** | **+2,989** (19,197 → 22,186) | | +3,000–6,000 |

Over the guesses, with the reason: `draw.ring`'s first use by 5 (its normal and radius),
`dt` (the frame clock's read, its schema checked: `dt_secs` first, an `f32`), and a socket
used as a value (`model-pose#frame-of` with its own answer area, the answer read into a
point, and the model's root and then the origin where the model has no such socket). A
socket written as a draw's end, the example's, needs none of that. A further
socket end costs less than a place end: the call passes the entity alone.

Pins: every pinned mod is byte for byte what main built (nova, belt, grapple without its
rope, towers, coin, auction, crops, magpie, beltworks, the questbook).

## 7. Load, measured

`e2e/manifold/tests/rope_load.rs`, at release, the test binary pinned to CPUs 0-3, the lease
alone. An observer (E1's harness client) with 1, 10 and 100 anchored
ropes in view, things on a grid three metres apart in front of it; its own body carries the
rope with no anchor. 30 frames to warm, then the mean over 600. Fuel is the module's own
instructions in its frame system (the engine's frame grant counts it); the time is the
observer's whole frame: the engine's frame systems, the poses, the frame driver with its
staging, and the mod.

| Ropes in view | Fuel a frame (gate) | Fuel a further rope | The observer's frame (gate) | Spec's guess (fuel; time) |
|---|---|---|---|---|
| 1 | 2,281 (2,509) | | 26–27 µs | 1,500–4,000; under 50 µs |
| 10 | 12,928 (14,220) | 1,183 | 37 µs | 4,000–12,000; under 150 µs |
| 100 | 119,398 (131,337) | 1,183 | 158–167 µs (183) | 30,000–90,000; under 1 ms |

The fuel gates were set on engine `58f1705998`; fuel reads the same on `44c802c4dd`, in
every run. The times are three runs at full power on `44c802c4dd` (2026-11-18, cores at
4.7 to 5.0 GHz). The gate is the orchestrator's re-set, the higher of the first two + 10%;
the third asserted it (158 µs). The first gate,
1,533 µs, was set from runs while the laptop's cores were locked at about 600 MHz after a
resume from sleep (2026-11-17 17:34 to 2026-11-18 12:18), which read 224–271 / 323–340 /
1,363–1,394 µs.

**Flat**: a further rope costs 1,183 fuel from 1 to 10 and from 10 to 100 (asserted within
3%). Stage 0's Rust skeleton spent 2,848 a rope through the SDK's three systems.

Over the guesses, with the reason. **Fuel**: a further rope is 1,183 against 300 to 900.
`rope_load.rs::the_walk_alone` splits it (printed, not gated): a further entity whose
client component has the rope's need and an empty `on frame` costs 774 (1,103 a frame with
none in view, 78,503 with 100). So a rope is 774 for the walk and its frames, and 409 for its
`if let` and drawing (about what the spec guessed for a whole rope). The 774 isn't split
further. By the code, a client run reads every part of its component and of what it needs
before `on frame` runs (`Touch::client`), whether the body reads it or not; reading only
what the body touches, as a server run does, is on the later list.

**Time**: within the spec's guesses at 1, 10 and 100 ropes, though not the same measure:
the spec guessed the guest and its staging, and the test measures the whole frame, which
the harness doesn't split. From the first run's rows, a further rope adds about 1.2 to
1.4 µs (1.2 from 1 to 10, 1.4 from 10 to 100) and the rest, about 25 µs, is the frame
without ropes: the engine's frame and the mod's fixed part, not split. The slope holds the
engine's work a rope (its staging, the socket found, the shape checked) as well as the
mod's.

## 8. Ladder

25 parse, 24 check, 33 of 36 mistakes, 24 compile (`docs/ladder.md`), from 25 / 23 / 33 of
36 / 22 at rung 13's end: `grapple_rope.pta` checks, and it and `grapple.pta` compile.

## 9. Calls made

For `docs/decisions.md`, which this rung did not edit. The answers' decisions are built as
decided; these are mine.

1. Stage 0's skeleton is a Rust SDK mod, not Patina: the spec's way to see the engine's client
   path before the compiler targets it.
2. A client component's parts always replicate, whether or not server code reads them; its
   vars' part never does.
3. One frame system a mod, its client components in source order, one `draw-frame` call a
   frame; the shape buffer is sized for the mod's largest encoder.
4. A socket key's name part is the model's socket name (`@base:hand_r` is `hand_r`), checked
   against the catalog's `socket` entries.
5. On a client an entity's id is this machine's handle (the lasting id isn't sent): ids
   compare only on one machine.
6. `me` before the body spawns ends that entity's frame (no made-up player), with no problem
   reported: it isn't the script's mistake.
7. A fault is contained to the entity's frame: its shapes and var changes dropped, the
   others drawn, reported through E8 with its line.
8. A frame run writes back the client component's vars part alone: the all-frames write-back
   wrote a need's synced part it had only read, which the engine rightly refuses.
9. q3's fix stays "differs".
10. The e2e stand-ins name the socket `base:hand_r` in `assets.txt`.

## 10. Not built, and the later list

- **The browser** (answer 9: its own rung, next): client and predicted code have no browser
  form yet (E6).
- **A client run reads only what its body touches** (polish): today it reads every part of
  its component and its needs; an entity walked with an empty `on frame` costs 774 fuel
  (section 7).
- Seen, not traced: the all-frames write-back judged the need's public part changed on the
  client (call 8 avoids it; the cause is unknown).
- Camera shake (`add-shake`), local effects, colours and widths, text and markers; requests
  and screens from client code; `sync(owner)` reads (answer 8, through `me` later); `play_cue`
  and `random` in client code (they check; not tested).

## 11. The base library

| The example names | Stands in |
|---|---|
| `base:hand_r`, the humanoid model's right hand | `tests/mods/base-standins/assets.txt` (`socket base:hand_r`) |
| the rope's look | fixed this rung (answer 7), in `docs/limits.md` |

## 12. Commits

`ce2a6f9` stage 0, the skeleton through the engine's client path · `e7986f8` stages 1 and 2,
client code's rules and its frame run in the interpreter · `dc46018` stage 3, client code
compiled · `2896bf7` stage 4, the ladder · `86aa3f9` stage 5, bytes gated · `2c5fe78` a
socket end is the engine's anchor; the fault log stand-in gone · `a5425a1` stage 6, the rope
in the engine, `me` · `e2a064b` client vars (E5) and the reported fault (E8) · `57dba5e` the
presser's own rope (D4) · `86d834c` stage 8, the load gated; a socket as a value gated ·
`98a6c3b` `docs/limits.md` · `628271f` a reported fault's line asserted · `91e4a4f`
verification speed (`test-fast`, `release-gates.sh`) · `e07bb35` this report · the last:
the presser test waits on D5, `towers.rs`'s idle-call cost is a release gate, stage 0's
probe removed · `dd3db3b` the 100-rope time gate re-set after the CPU lock · the last: the
presser test un-ignored (D5).
