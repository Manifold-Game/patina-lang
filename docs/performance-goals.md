# Performance goals

The speed targets Patina is held to, and where each stands. Every figure is measured
unless it says otherwise. Compute is from [performance.md](performance.md): the laptop,
pinned to its fast cores, engine `d3bc73a70b`, after the compiler's first optimisations
(2026-11-19). Reloads are from the slice reports, and calls from
[slice-8-costs.md](slice-8-costs.md). How it was measured, and why each miss misses,
is in performance.md.

## Speed

A Rust mod compiles through LLVM, which inlines, optimises loops and vectorises, before
Cranelift turns its WebAssembly into machine code. Patina skips LLVM: its own compiler
folds constants, drops integer checks it can prove, indexes maps and inlines small
functions, then leaves the rest to Cranelift. Static types make that enough: types are
inferred but enforced, so nothing is boxed or looked up at run time.

| Target | Measured | Holds |
|---|---|---|
| Tight compute loops about 2–4× slower than a Rust wasm mod | `ints` 1.57×, `structs` 1.01×, `maps` 1.20×, `floats` 0.98×, `strings` 0.44×; geometric mean 0.96× | all five, better than the target |
| Gameplay code about 1–1.5× a Rust wasm mod | a scout's run 47.7 µs against 70.1 µs (0.68×); a timer's dispatch alone 0.89× | yes, faster than the Rust mod |
| About 2–5× slower than native | `ints` 2.58×, `floats` 2.53×, `structs` 2.47×, `maps` 1.77×, `strings` 1.19× | all five |
| 5–20× faster than CPython | `ints` 25×, `floats` 17×, `structs` 74×, `maps` 7.1×; `strings` 4.0× | four of five |
| 5–20× faster than standard Lua (5.4) | `ints` 6.8×, `strings` 6.3×, `structs` 93×; `floats` 3.4×, `maps` 0.77× | three of five |
| 5–20× faster than Luau and GDScript | not measured: neither is installed | not known |

The misses:

- **`floats` against Lua 5.4** is the sandbox's, not Patina's: the Rust wasm mod is 3.4×
  too. The engine makes every NaN canonical after every float operation, which costs
  31% on `floats`; doing it only where a NaN's bits can be seen is the engine's call.
- **`maps` against Lua 5.4.** Lua's table is unordered. A Patina map keeps its order,
  and `m[k] = (m[k] ?? 0) + 1` finds its key twice, since `+=` through a key isn't built.
- **`strings` against CPython.** The kernel spends its time in CPython's C built-ins.
  Nothing in Patina to fix.

**Fuel**, each mod's budget (100 million a tick by default): on four compute kernels
Patina spends 1.22× to 1.69× the Rust mod's fuel for the same work, and on `strings`
0.68×. On gameplay code it spends 0.13× (34,000 a scout's run against 272,000), because
it lowers straight onto the engine's calls where the Rust SDK decodes rows.

For comparison, the projections these targets came from put LuaJIT at 1.5–5× slower
than native; it measured 0.65× to 5.15×.

## Calls

| Call | Cost |
|---|---|
| An engine call from a script | about 0.4 µs (the scouts' position reads) |
| A call into another mod (native, release) | about 1.1 µs plus the function's work; a call through a trait 1.40 µs |
| A Patina mod calling another Patina mod's function | 2.35 µs when it stores a var, 1.57 µs when it only answers |
| A call onto another entity's component in the same mod | 0.48 µs when it reads, 0.82 µs when it stores |
| The same in the browser | 0.5–2 µs projected, not measured |

A few calls into another mod per event cost nothing that matters. A tight loop over
another mod's small maths helper is the risk. Calling one function on every thing in a
list costs one crossing each: one crossing for each kind of thing (the engine's
`call-each`) is designed and not built. Copying such compute-only functions into the
caller is not planned for the first version.

**Risks still to watch:** a run's strings aren't freed until the run ends, so a run that
makes very many meets the 64 MiB run memory first (not measured); and only the laptop
is measured, not the browser host or the Windows desktop.

## Iteration

The target: a save is live in the running game in well under a second, with the world
keeping its state and paused code carrying on.

| Step | Measured (native) |
|---|---|
| A full build of an example mod | 22–58 ms |
| A rebuild of one edited body | 24–41 ms |
| A save live in the engine, headless | 92–594 ms with the watch polling twice a second; the largest example 76–81 ms since the file system wakes it (747) |
| A save live in the game | 0.46–0.7 s |

That holds on every example, with Cranelift alone, the one tier for 1.0 (747). The
largest example's save is gated natively (`reload_load`).

- **The browser.** A save reloads there too, between ticks, and isn't timed. Publishing
  for it (the compiler, jco's transpile and the parity gate in Chromium) takes
  1.9–2.4 s. A mod loads in a fresh page in 88–92 ms cold and 8.3–9.3 ms warm, gated.
- **Two compile tiers**, Winch while editing and Cranelift at publish, are not built:
  the engine compiles every mod with Cranelift. The decided order is to measure
  Cranelift first and add Winch only if it misses. On the examples it doesn't.
- **Errors at save.** Type errors, misspelled events and missing `with` filters are
  caught before the code runs (`patina watch`). If a save doesn't compile, the world
  keeps running the last version that did.
- **For comparison,** a Rust mod needs a cargo build (seconds to minutes) and a reload.

## Costs in the game

The engine's cost ledger records each script run's wall time beside its fuel: server and
client systems, timers, brush kernels and the AI block, summed in nanoseconds. The costs it
sends a development session carry both. Wall time is a report: the budget decides by
fuel alone, which is the same on every machine.
