# Slice 1: the click counter, end to end

The first slice of the compiler, built by path rather than by feature
([architecture](compiler-architecture.md), "The first slice"): every stage from source to
a running, live-reloading Manifold mod exists in the design it will keep, each handling
the counter's subset of the language. This page records what each stage does now, what
was verified and how, the decisions taken, the engine change the slice needed, and what
comes next.

The slice's mod is [`tests/mods/patina-counter`](https://github.com/Manifold-Game/patina-manifold/blob/HEAD/tests/mods/patina-counter):

```rust
// A click counter: every use counts, and every tenth one says so.
component Counter {
    sync var clicks = 0

    on use(by: Player) {
        clicks += 1
        let lap = clicks % 10 == 0
        if lap {
            by.tell("Ten more!")
        }
    }
}
```

with an archetype (`patina-counter:post`: a position, a use volume on the mod's
`patina-counter:use` action, and the counter's parts), the action on E, and a HUD layer
that lists every counter the player can see:
`ForEach(binding: "all(patina-counter:counter, first: 4)", …)` with
`Label(text: Bind("e/patina-counter:counter.clicks"))`.

The syntax follows the decisions rather than the brief's sketch: handlers sit inside the
component, members are used by their bare name (C7: `clicks`, not `self.clicks`), and the
handler's parameter is typed `Player` to run only for players (D21).

## What each stage does now

| Stage | Crate | Now |
|---|---|---|
| Lex | `patina-syntax` (`lex.rs`) | Every byte is a token; trivia kept; each line break classed as a statement end or a continuation by the grammar's rules |
| Parse | `patina-syntax` (`grammar.rs`, `tree.rs`, `ast.rs`) | A lossless tree (the file prints back byte for byte) with error recovery that always makes progress; components, `var`/`sync var`/`let` members, handlers, `let`, assignment and compound assignment, `if`/`else`, `return`, expression statements, literals, names, unary and binary operators by precedence, member calls with bare and labelled arguments. Typed views over the tree. It survives every file of the corpus |
| Items | `patina-sema` (`items.rs`) | Per-file item trees: component signatures (vars with type, audience, starting value; handler headers with their event and filtered parameters); C8 casing, duplicate members, unknown events with a quick fix; a shape hash without positions |
| Resolve and check | `patina-sema` (`check.rs`, `thir.rs`) | Locals, parameters, bare members, host functions; `int`, `bool`, `string`/`text`, `Entity`, `Player`; bidirectional literals (a string is text where text is expected, C11); the local-shadows-member rule; `/` refused with a `div` fix (B8); first-bare-then-labelled arguments (C12). Output: typed bodies |
| Diagnostics | `patina-sema` (`diag.rs`) | One type for every stage: code, primary span on the token, labels, help, quick fixes; rendered with the source line and a caret |
| Lower | `patina-ir` (`lower.rs`, `frame.rs`) | A handler becomes `Counter.use(frame, self, self_id, by…)`: vars are loads and stores on the state frame, `div` and `%` round down and fault on zero (and on `MIN div -1`), statements carry positions, host calls and faults stay host instructions |
| Runtime | `patina-ir` (`runtime.rs`) | Bump allocator, `cabi_realloc`, heap reset, string equality: PIR built in Rust |
| Host lowering | `patina-manifold` (`glue.rs`, `codec.rs`) | `tell` and faults lowered onto the host's imports through the canonical ABI; the entity-event handler system; payload skipping generated from the contract's schemas; part decoders and encoders |
| Code generation | `patina-wasm` | PIR to a validated core module with `wasm-encoder`: name section, `manifold.debug` (files with SHA-256, functions, statement line tables, fault sites, cost labels), canonical ABI signatures and layouts from `wit-parser`, then `wit-component` |
| Package | `patina-manifold` (`decls.rs`, `package.rs`, `screens.rs`) | `ModDeclarations` encoded from the contract's schema at its envelope version (parts, persist rows, the system, the runtime resource, `memory = scratch`); `contract.toml` from the component's imports and the signature list; persist versions from a shape ledger (`.patina/shapes.txt`); the HUD's bindings checked against the scripts; atomic writes |
| Database | `patina-db` | Memoised parse, items, check (per body, keyed by body text and signature shape, stored relative to the body's start) and lowering; a build reports what it reused |
| Driver | `patina` | `build`, `check`, `watch` (polls the scripts and screens every 100 ms) |

The compiler's library crates build for `wasm32-unknown-unknown`
(`cargo check --target wasm32-unknown-unknown -p patina-db`).

A full build of the counter takes 22 to 25 ms on the desktop (an 18 KiB component),
after reading the host bundle once per session (about 60 ms).

## The four done checks

All four pass, each verified twice: in the real game (the engine's test game, `canary`,
at `local-release`, with the mod as a dev mod in a throwaway `MANIFOLD_HOME`, driven by
`MANIFOLD_STARTUP_CONSOLE` and checked from the log and `MANIFOLD_FRAME_STRIP`), and
automatically in a headless server (`e2e/manifold/tests/counter.rs`, on the engine's mod
test harness).

### 1. It loads, and the HUD counts up: passed

- **Game.** `MANIFOLD_STARTUP=ready`; `/entity spawn patina-counter:post`; three
  `!hold patina-counter:use 3` presses (the real input path: the server's interaction
  system raises `interacted`). `/entity get #5 patina-counter:counter--public` printed
  `{ clicks=3 }`. The frame strip shows the HUD layer reading "Clicks 1" after the first
  press and "Clicks 3" after the third. A second run of ten presses, on the engine with
  the fix below, shows "Clicks 2" ([frame](slice-1/hud-2-clicks.png)) and then "Clicks
  10" with the chat line "Ten more!" on screen
  ([frame](slice-1/hud-10-clicks-told.png)); the log has `[message] chat: Ten more!`.
- **Headless.** The test boots the compiled mod, joins a player, spawns a post, and
  uses it twelve times through `interaction::use_entity` (the decision a press makes),
  checking the synced part after each: 1, 2, … 12.

### 2. Change `10` to `5` and save: passed

- **Game.** With `patina watch` running, twelve presses (the tenth said "Ten more!"),
  then `sed` changed `% 10` to `% 5` in the file. `patina watch` rebuilt in 22 ms; the
  engine's code watch logged `reloaded patina-counter (generation 1)` **0.32 s after the
  save** (0.30 s on a second run). Three more presses: `clicks=15`, and at 15 the new code said "Ten more!". The
  count went 12 to 15 across the reload.
- **Headless.** The reload came 326 ms after the save; the count stayed 12 and the next
  use made 13; the synced part is still saved at persist version 1 after the reload
  (this assertion found the engine bug below).

Most of the second is the engine's watch, which polls twice a second; the compile is
about 2 % of it.

### 3. Write `self.clicks += "a"` and save: passed

Written as `clicks += "a"` (members are bare, C7; `self.clicks` is its own error,
P0204/P0310).

- **Game.** After three presses the line was saved with the error. `patina watch`
  printed

  ```text
  error[P0306]: `clicks` is an int, so `+=` needs an int, but this is a string
    --> scripts/counter.pta:6:19
    |
  6 |         clicks += "a"
    |                   ^^^
  ```

  and wrote nothing. No reload happened; two more presses made `clicks=5`: the old code
  kept running. (Once, the watch read the file while `sed` was rewriting it and saw it
  empty; it reported that the HUD's binding named no component, wrote nothing, and built
  the full file on the next poll: a half-written save is just another save that does not
  compile.)
- **Headless.** The diagnostic is at line 6 on the `"a"` token, P0306; nothing reloads
  over 40 ticks; the next use counts.

### 4. A trap shows as a `/scripts` problem with its line: passed

The fault: `let none = clicks - clicks` then `let lap = clicks % none == 0`.

- **Game.** After the reload, a press failed the run. `/scripts problems` printed
  `#1 tick 881: patina-counter: entity_events · Counter.use failed at
  scripts/counter.pta:8:19: % by zero (strike 1 of 3)`, and `clicks` stayed 5: the run
  was undone. Saving the original code reloaded again (generation 2) and the count went
  on to 6. The trap's backtrace names `Counter.use`, `patina.dispatch.Counter.use`,
  `patina.sys.entity` and `patina.export.run_system` from the name section.
- **Headless.** The problem's reason says "by zero", its primary position is
  `scripts/counter.pta` line 8 (the fault's site, from `diagnostics.failing`), and its
  next frame is `Counter.use` at line 8 **resolved through the line table** (the trap's
  body offset), so both of the debug section's routes work. Its label is `Counter.use`.

## Engine change

One, in a new worktree and branch off `claude/engine-gaps-final` (`29266343a`):

- worktree `.worktrees/patina-slice`, branch `claude/patina-slice`;
- commit `c6daafb97` "code reload: keep a v14 mod's declared persist rows at a reload"
  (local, not pushed).

**Declared persist rows at a reload.** `ServerSession::reload_mods_code` took a mod's
persist rows only from `data/declarations/persist.ron`. A mod that declares them on its
components (`ComponentDeclWire.persist`, declarations v14, which Patina uses) was
therefore reloaded as "saved by nothing": the reload applied, but from then on its
components were not saved. The boot already merges the two (`ModuleContent::decode`);
the reload now does the same (`code_reload::with_declared_persist`), refusing a row in
both places as the boot does. Unit tests in `manifold-host-core` (its 133 lib tests
pass), the headless Patina test (which fails without the change: `left: None, right:
Some(1)`), and the engine's own `live_state_migration_e2e` (3 pass) and `code_watch`
tests. All four game checks were run again on a game built with the change. The live-state-migration spec's as-built notes
record it.

Nothing else in the engine changed: the compiler emits an ordinary game-module component
that the engine loads, reloads and diagnoses unchanged.

## Decisions taken, and their trade-offs

- **The front end is ours, salsa-shaped.** An in-house database with early cutoff per
  body; salsa stays the fallback if the language server needs cancellation (architecture
  doc). Measured: an edit inside the handler checks and lowers one body; text added above
  it reuses the check.
- **A new tree parser beside the recogniser.** The recogniser covers the whole draft
  grammar but builds nothing; the tree parser covers the slice and grows rung by rung.
  The gap report keeps using the recogniser until the ladder's first rung reaches it.
- **PIR flattens language values into machine slots at lowering** (a `Player` is three
  `i64`s). Simpler than composite slots in PIR; the cost is that PIR no longer says
  "this is a player", which a later optimiser or debugger might want.
- **Glue is PIR, the runtime is PIR.** One toolchain and no runtime blob; the cost is
  writing codecs with a builder rather than in Rust.
- **Bindings are a table in the Manifold backend, for now.** The end state is a host
  prelude in Patina over a foreign-function form, which needs records and variants.
  The table already names its targets by host description names and reads every number
  (event bit, variant index, enum cases, layouts) from the bundle.
- **Scratch memory, reset at post-return.** Every export has a `cabi_post_*` that
  resets the heap after the host has read the results; resetting at entry would free the
  arguments the host just allocated. A borrowed bundle handle is given back before
  `run-system` returns, as the canonical ABI requires (the first load trapped on this).
- **Entity events come through one subscription per mod**, kept in a server-only runtime
  resource (`patina-counter:patina-runtime`), because the engine's declared handlers
  (`ScriptDecls.handlers`) take host-event kinds only. Each event runs in its own nested
  run; a fault undoes only its event.
- **Persist versions are the compiler's**, from a shape ledger kept in the mod folder;
  the counter's parts are at version 1.
- **Text is sent with the engine's verbatim key** (`engine.plain`) rather than a
  catalog key: collecting `text` literals for translation (C11) comes with its rung.
- **Integer arithmetic wraps.** The decisions do not say what `+` does on overflow;
  `div` and `%` fault on zero as the language's runtime faults do. This needs a decision.
- **`/` on ints is an error with a `div` fix**, since floats are not in the slice.

## Engine gaps and risks seen

- **Declared entity-event handlers.** Script-host-access §1.1 designed them; as built,
  `HandlerDecl.kinds` are host-event kinds and `entity.take-events` drains without acks.
  So entity events taken in a call that then traps are lost (host events would be
  redelivered), and the subscription lives in a guest resource. The engine should accept
  entity kinds on `HandlerDecl` and fill the inbox as it does for host events; the
  backend then drops its runtime resource with no change elsewhere.
- **The subscription across a restart.** Guest host resources and subscriptions both
  appear to be per session (resources are inserted with their defaults at world-ready);
  this was not checked across a save and restart. The declared handlers above remove the
  question.
- **The reload persist bug** above, fixed.
- **Engine-side `use`.** `on use` maps onto `interacted` with kinds `Used` and
  `HoldCompleted`; a hold's start and cancel are not exposed yet.
- **A client's instance** of a reloaded mod is not swapped (the engine's as-built note);
  harmless for server-only Patina code, a gap for `client component`s.

## Spike risks as they look now

- **`wait`.** The run-per-event structure, the stable function names (`Counter.use`) and
  the scratch-memory contract all held. The state frame is already a block of memory the
  glue fills and writes back, which is close to what a paused frame's locals need. The
  risk is unchanged: liveness across waits in loops, and `wait first`.
- **Generics and traits.** Nothing in the slice touched them. PIR being monomorphic and
  flat makes instantiation the natural route; the flattening decision above makes
  trait objects (a value plus a table) slightly more work.
- **Predicted halves.** The host lowering pass is per instruction, so a predicted half
  that refuses non-predictable bindings is a filter on the same pass. The engine does not
  swap client instances at reload yet, which predicted code needs.
- **Field-changing reloads.** The persist bug shows this path is less exercised than the
  docs suggest; adding a var, renaming with `was`, and moving a var between audiences
  should be the next reload tests, before the studio relies on them.
- **New: event delivery.** Lost entity events after a trap (above) matter more once
  handlers do more than count.

## Commits

patina-lang (`main`, local):

- `6cf30ab` Add the compiler architecture
- `7107cea` Build the first slice of the compiler: source to a Manifold component
- `d711002` Add the engine end-to-end test and the conformance ladder
- `548f58d` Format the compiler crates with rustfmt
- this report, with the README's status line

Engine (`claude/patina-slice` in `.worktrees/patina-slice`, local, on
`claude/engine-gaps-final` at `29266343a`):

- `c6daafb97` code reload: keep a v14 mod's declared persist rows at a reload

## How to run it

```sh
tools/link-engine.ps1 <engine checkout>          # engine/ for the host bundle
cargo test                                         # every stage, and the counter against the bundle
cargo run -p patina -- build tests/mods/patina-counter --engine engine
cargo run -p patina -- watch tests/mods/patina-counter --engine engine
canary --singleplayer --dev-mod tests/mods/patina-counter   # then press E near a post
cd e2e/manifold && cargo test -- --nocapture       # the headless end-to-end test
```

## The next rung

The ladder (`docs/ladder.md`) stands at 0 of 25 scripts on every rung: the corpus uses
far more than the counter. The next rung is the **locked door and its hinge**
(`examples/scripts/01-door`), which the corpus already pairs with five deliberate
mistakes. It needs, in order of the pipeline:

- assets as literals (`@base:brass_key`) and settings (`let` in a component), with their
  values in data;
- `needs hinge: Hinge` and calls into another component's `pub fn` (`hinge.toggle()`),
  the first cross-component call;
- `if … else` with calls on both sides, and `player.inventory.has(key)`: a host query
  binding with a result;
- units (`90deg`) and floats, for the hinge's angle;
- `entity.model.part(…)` and a motion, the hinge's swing, through the host.

Its mistakes (`k1` an unknown item, `k2` a filter that is too wide, `k3` a misspelled
function, `h1` a clash with a member, `h2` a unitless angle) are the checker's targets for
rung 3. Doing the door also forces the host prelude to move from a Rust table into
Patina source, which is the right moment for it.
