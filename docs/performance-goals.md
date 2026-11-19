# Performance goals

These were projections, made before the compiler existed, from how similar systems
behave. **They are now measured: [performance.md](performance.md)** has the numbers,
which targets hold, and why the misses miss (2026-11-19: against a Rust wasm mod,
compute loops hold on four kernels of five and gameplay code is faster than the Rust
mod; against native and Lua 5.4 several miss, mostly for the sandbox's and the integer
semantics' sake, and maps are far too slow). The tables below are the projections as
they were given.

## Speed

A Rust mod compiles through LLVM, which inlines aggressively, optimises loops and
vectorises. Only then is it turned into WebAssembly and compiled to machine code by
Cranelift. Patina skips LLVM: its own compiler applies light optimisation, emits
WebAssembly, and leaves the rest to Cranelift.

| Code | Patina compared with a Rust wasm mod |
|---|---|
| Tight compute loops | about 2–4× slower |
| Typical gameplay code | about 1–1.5×. Most time is spent in engine calls, which run as native Rust whichever language made them |

Compared with native code, for compute-heavy work:

| Language | Relative to native |
|---|---|
| CPython | ~30–100× slower |
| Standard Lua, GDScript | ~20–50× slower |
| Luau | ~10–30× slower |
| LuaJIT | ~1.5–5× slower |
| **Patina (goal)** | **~2–5× slower** |

The goal is **5–20× faster than Python, Lua or GDScript**, in the same league as C# or
Java. Static types are what make that possible: types are inferred but enforced, so
nothing is boxed or looked up at runtime.

**Risks to watch:**
- How lists and text are managed in memory (reference counting or garbage collection).
- The cost of crossing the sandbox, roughly tens of nanoseconds per engine call. Host
  APIs should offer batched queries rather than one call per entity.
- A call into another mod runs in that mod's own sandbox: about 1.1 µs natively plus
  what the function does (measured 2026-11-14; a Patina mod calling another Patina mod's
  function that stores one var is 2.35 µs, `docs/slice-8-costs.md`). The browser's 0.5–2
  µs is a projection, not measured. A few per event is nothing; a tight loop over
  another mod's small maths helper is the risk. Calling one function on a list of things
  is one crossing each: one crossing for each kind of thing in the list is designed (the
  engine's `call-each`) and not built. Copying such compute-only functions into the
  caller is not planned for the first version; it can come later if measurements show
  the need.

## Iteration

The loop we are aiming for: save, then an incremental Patina compile (milliseconds), then
baseline machine code from Winch (milliseconds), then a hot swap into the running game.
That is well under a second, and the world keeps its state; paused code carries on.

- **Two compile tiers**, as browsers have: Winch while editing, and an optimised
  Cranelift build in the background and at publish.
- **Errors at save.** Type errors, misspelled events and missing `with` filters are
  caught before the code runs. If a save doesn't compile, the world keeps running the
  last version that did.
- **For comparison,** a Rust mod needs a cargo build (seconds to minutes) and a reload.
