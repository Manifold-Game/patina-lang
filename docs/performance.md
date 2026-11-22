# Performance: what Patina's speed is, measured

[Performance goals](performance-goals.md) gave Patina's speed targets before a compiler
existed. This page measures them: the same work in Patina, in Rust compiled to a wasm
guest in the same engine sandbox, in native Rust, and in LuaJIT, Lua 5.4 and CPython. The
harness is `bench/` ([its README](../bench/README.md)); the figures below are one run of
`bench/run.sh`, `bench/results/2026-11-19-0235-0e60c14.jsonl`.

**Where and on what.** 2026-11-19, the laptop (Ryzen AI 9 HX 375), every row pinned to
CPUs 0–3 (its full-speed Zen 5 cores, 4.8–5.0 GHz by `power-check` before the run), the
machine held alone through the build lease. patina-lang `0e60c14` (main `3546c72` and
the bench), engine `d3bc73a70b`, rustc 1.96.1, CPython 3.14.9, Lua 5.4.9, LuaJIT 2.1.
GDScript and Luau are not installed, so their rows in the goals stay projections.

## The verdict

| Target (from the goals) | Measured | Holds? |
|---|---|---|
| Tight compute loops about **2–4× slower than a Rust wasm mod** | `ints` 2.36×, `structs` 2.43×, `floats` 0.99×, `strings` 0.44×, **`maps` 28×** | **On four of five.** `floats` and `strings` beat it. `maps` misses by a wide margin: a map finds a key by looking at every entry. |
| Typical gameplay code about **1–1.5× a Rust wasm mod** | `scouts` 0.68×, the timer's own dispatch 0.89× | **Yes, better than the target.** Patina is faster than the Rust guest here. |
| **5–20× faster than CPython** | `ints` 17×, `floats` 16×, `structs` 31×, **`strings` 3.8×**, **`maps` 0.31×** | **On three of five** (`structs` past the range). CPython is faster on `maps` and only 3.8× slower on `strings`: those kernels run inside CPython's C built-ins. |
| **5–20× faster than standard Lua** (5.4) | `structs` 37×, `strings` 6.1×, **`ints` 4.55×**, **`floats` 3.5×**, **`maps` 0.03×** | **On two of five.** `ints` just misses (Patina's checked arithmetic); `floats` misses for the sandbox's sake (the Rust guest only manages 3.4× too); `maps` misses for the map. |
| Patina **2–5× slower than native** | `ints` 3.9×, `floats` 2.6×, `strings` 1.2×, **`structs` 6.0×**, **`maps` 41×** | **On three of five.** |
| LuaJIT **1.5–5× slower than native** | 0.65× to 5.15× | LuaJIT is better than projected: at native speed on `floats`, `structs` and `strings`, faster than Rust's `HashMap` on `maps`. It is 3.8× faster than Patina in the geometric mean, and slower only on `ints`. |

In one line: **Patina is where the goals put it against a Rust mod, and ahead of it on
gameplay code; it misses against native and Lua 5.4 mostly because of the sandbox and
the decided integer semantics, which tax a Rust mod alike; and its maps are far too
slow.** Each miss is taken apart [below](#why-the-misses-miss), with what would fix it.

### After the compiler's first batch of optimisations (2026-11-19)

The misses above that were the compiler's are fixed ([below](#the-compilers-share-fixed-batch-1-2026-11-19)):
checks on constants folded before the meter counts them, integer checks the compiler
can prove taken out, a map index, and small functions inlined. The same harness,
machine, cores and engine (`bench/results/2026-11-19-0436-opt1-tidy.jsonl`):

| Target | Measured after | Holds? |
|---|---|---|
| **2–4× slower than a Rust wasm mod** | `ints` 1.57×, `structs` 1.01×, `maps` 1.20×, `floats` 0.98×, `strings` 0.44×; geometric mean **0.96×** (2.35× before) | **On all five, better than the target.** |
| **5–20× faster than CPython** | `ints` 25×, `floats` 17×, `structs` 74×, `maps` 7.1×, **`strings` 4.0×** | **On four of five** (`ints` and `structs` past the range). `strings` is CPython's C built-ins. |
| **5–20× faster than standard Lua** (5.4) | `ints` 6.8×, `strings` 6.3×, `structs` 93×, **`floats` 3.4×**, **`maps` 0.77×** | **On three of five.** `floats` is the sandbox's (the Rust guest is 3.4× too); `maps` is Lua's table against a map that keeps its order and finds a key twice for `m[k] = (m[k] ?? 0) + 1`. |
| Patina **2–5× slower than native** | `ints` 2.58×, `floats` 2.53×, `structs` 2.47×, `maps` 1.77×, `strings` 1.19× | **On all five** (`maps` and `strings` faster than the range). |

Fuel follows: Patina spends 1.44× the Rust guest's on `ints` (5.25× before), 1.69× on
`structs` (4.40×), 1.22× on `maps` (17×) and 1.47× on `floats` (2.10×), in the same
time or less: what is left is operators Cranelift still removes (a loop's flag, the
copies a `for` makes of its counter), the next batch's to find.

## The workloads

Every language runs the same five kernels at the same sizes and must give the same
answer (the harness checks it), so a kernel that does less work can't look fast. Each
is written as that language's programmer writes it; nothing on the Patina side is
hand-tuned that the Rust side doesn't get.

| Kernel | What it does | Size |
|---|---|---|
| `ints` | the total Collatz steps for every start 1..N: `%`, `div`, `*`, `+`, a while in a for | N = 100,000 (10.8 million steps) |
| `floats` | Mandelbrot: the points of an S×S grid still bounded after I iterations | S = 400, I = 100 |
| `structs` | a damped 3-D spring integrated with a vector struct `V` and its methods `plus`, `times`, `dot` | 300,000 steps |
| `maps` | 100,000 pseudo-random draws counted into 256 buckets, `m[k] = (m[k] ?? 0) + 1` | |
| `strings` | build `"quest{i % 97}/task{i % 13}"`, test `starts_with` and `after` | 100,000 keys |
| `scouts` (gameplay) | 48 scouts, every tick: own position, `entity.nearby(Marker, within: 12m)`, each found marker's position, the nearest, two synced vars | 400 markers on a 2 m grid; about 112 found by each scout |

- **Patina** (`bench/patina`): a component per kernel, its size a setting, the kernel a
  function of the component (`structs`: methods of `V`), run by `on every 0.025s` (each
  tick) into a `sync var`. A map can only live in a component's `var`, so `maps` keeps
  it there and empties it as it sums; a list a script builds doesn't exist yet, so
  there is no array kernel.
- **Rust** (`bench/kernels`): idiomatic Rust, cargo's release profile as a mod author
  has it (no overflow checks; the kernels never overflow, so the answers agree). One
  source for **native** (`bench/native`) and for the **Rust wasm guest**
  (`bench/rust-guest`): a mod built by the engine's own `cargo-mod`, whose components
  carry entity timers run by one timer system, the dispatch Patina's `on every`
  lowers to. Its `scouts` use the SDK: `Entities::offering` and `Entities::position`,
  the host calls Patina's `entity.nearby` and `.position` make.
- **CPython** (`bench/python/kernels.py`), **Lua 5.4 and LuaJIT**
  (`bench/lua/kernels.lua`, one source; LuaJIT, being Lua 5.1, gets `math.floor(a / b)`
  where 5.4 has `a // b`). `scouts` exists only in the two guests: it is about engine
  calls.

**How each is timed.** Three warm-up runs, then nine measured; the median.
Native and the interpreters time one call in-process (`Instant`, `perf_counter`,
`os.clock`, which is CPU time, equal to wall time for a pinned single thread);
interpreter start-up isn't counted. Patina and the Rust guest run in one headless
server (`e2e/manifold/tests/speed.rs`): each kernel's entity spawned alone, each run a
tick, read from the engine's cost ledger (the wall time and fuel of the mod's timer
system in that tick). Both guests run on the game-module sandbox a delivered mod gets:
Cranelift, the fuel meter and the NaN rewrite.

## The tables

Median wall time of one run, ms (min–max over the nine measured runs):

| Kernel | native Rust | Rust wasm guest | Patina | LuaJIT 2.1 | Lua 5.4 | CPython 3.14 |
|---|---:|---:|---:|---:|---:|---:|
| `ints` | 6.73 (6.71–6.78) | 11.13 (11.10–11.47) | 26.24 (26.19–26.41) | 34.69 (34.67–34.75) | 119 (118–121) | 433 (423–441) |
| `floats` | 9.05 (9.04–9.06) | 23.54 (23.34–24.08) | 23.33 (22.97–23.64) | 9.25 (9.24–9.25) | 80.87 (80.53–81.19) | 376 (375–423) |
| `structs` | 1.13 (1.13–1.13) | 2.80 (2.75–2.92) | 6.80 (6.77–7.09) | 1.13 (1.13–1.15) | 255 (254–257) | 208 (205–209) |
| `maps` | 0.79 (0.78–0.80) | 1.16 (1.15–1.17) | 32.37 (28.64–32.92) | 0.51 (0.51–0.52) | 1.09 (1.09–1.09) | 10.11 (10.08–10.16) |
| `strings` | 2.81 (2.80–2.81) | 7.58 (7.52–7.77) | 3.31 (3.24–3.74) | 3.03 (3.01–3.04) | 20.13 (19.93–20.18) | 12.54 (12.52–12.70) |

Ratios of the medians (above 1: the first is slower):

| Kernel | Patina / native | Patina / Rust guest | Rust guest / native | LuaJIT / native | Lua 5.4 / Patina | CPython / Patina | LuaJIT / Patina |
|---|---:|---:|---:|---:|---:|---:|---:|
| `ints` | 3.90× | 2.36× | 1.65× | 5.15× | 4.55× | 17× | 1.32× |
| `floats` | 2.58× | 0.99× | 2.60× | 1.02× | 3.47× | 16× | 0.40× |
| `structs` | 6.02× | 2.43× | 2.48× | 1.00× | 37× | 31× | 0.17× |
| `maps` | 41× | 28× | 1.47× | 0.65× | 0.03× | 0.31× | 0.02× |
| `strings` | 1.18× | 0.44× | 2.70× | 1.08× | 6.07× | 3.78× | 0.91× |
| geometric mean | 4.94× | 2.33× | 2.12× | 1.30× | 2.61× | 6.26× | 0.26× |

**Fuel** of one run in the engine (one unit a wasm operator, counted before Cranelift
optimises; deterministic, the same on every machine). The last column is how many
units Patina's code retires a microsecond: the meter's reference is 16,000–19,000
(`manifold-wasm-host-core/src/metering.rs:22`), so a figure well above it means
operators the meter charges and Cranelift removes.

| Kernel | Patina | Rust wasm guest | Patina / Rust | Patina's fuel per µs |
|---|---:|---:|---:|---:|
| `ints` | 1,195,918,419 | 227,834,810 | 5.25× | 45,574 |
| `floats` | 359,839,009 | 171,712,214 | 2.10× | 15,421 |
| `structs` | 118,801,384 | 27,004,186 | 4.40× | 17,479 |
| `maps` | 490,313,998 | 29,591,164 | 17× | 15,146 |
| `strings` | 84,579,166 | 114,760,613 | 0.74× | 25,514 |
| `idle` (dispatch) | 882 | 4,040 | 0.22× | |
| `scouts` (a scout's run) | 34,452 | 272,061 | 0.13× | |

**Gameplay.** A scout's run takes **47.7 µs in Patina and 70.1 µs in the Rust guest**
(0.68×); the 48 scouts' tick, 3.1 ms and 4.1 ms. A timer whose body only counts (the
dispatch alone, `idle`): 16 µs and 18 µs a run.

## Why the misses miss

Two diagnostics take the costs apart (both in `bench/run.sh`'s output):

- **The sandbox taken apart** (`speed.rs`, `sandbox`): the Rust kernels as a bare wasm
  module (`bench/kernels-wasm`) on the engine's own game-module wasmtime: plain, with
  the fuel meter, and with the meter and the NaN rewrite in the order the engine
  applies them. Its last column agrees with the Rust guest in the engine to within 4%,
  so a mod's dispatch is not part of a kernel's time.
- **Patina's variants** (`bench/patina/scripts/diag.pta`): a kernel with one cost
  taken away.

| Rust kernel | native | bare wasm | + fuel meter | + meter + NaN rewrite | Rust guest |
|---|---:|---:|---:|---:|---:|
| `ints` | 6.73 | 10.94 (1.63×) | 11.12 (1.65×) | 11.11 (1.65×) | 11.13 (1.65×) |
| `floats` | 9.05 | 17.12 (1.89×) | 17.37 (1.92×) | 22.77 (2.52×) | 23.54 (2.60×) |
| `structs` | 1.13 | 1.68 (1.49×) | 1.68 (1.49×) | 2.83 (2.51×) | 2.80 (2.48×) |
| `maps` | 0.79 | 1.08 (1.37×) | 1.14 (1.44×) | 1.14 (1.44×) | 1.16 (1.47×) |
| `strings` | 2.81 | 7.13 (2.54×) | 7.67 (2.73×) | 7.60 (2.71×) | 7.58 (2.70×) |
| `ints` with Patina's semantics (below) | 10.56 | 23.16 (2.19×) | 27.31 (2.59×) | 25.95 (2.46×) | – |

| Patina variant | ms | the kernel's ms | fuel | the kernel's fuel |
|---|---:|---:|---:|---:|
| `ints` with `n + n + n + 1`: no checked multiply | 25.42 | 26.24 | 1,235,132,215 | 1,195,918,419 |
| `maps` without the map: the draws alone | 0.48 | 32.37 | 14,101,435 | 490,313,998 |
| `maps` with 16 buckets, not 256 | 3.56 | 32.37 | 57,518,656 | 490,313,998 |
| `structs` with `V`'s methods written out: no calls | 2.74 | 6.80 | 48,601,354 | 118,801,384 |

### `maps`: the map looks at every entry (misses every target)

The map is 98.5% of the kernel: without it the draws take 0.48 ms of 32.4. A map
finds a key by walking its rows in order (`patina-ir/src/maps.rs:101`, `find`; the
cost is stated in `docs/limits.md`), and `m[k] = (m[k] ?? 0) + 1` walks them twice,
since `+=` through a key isn't built (`limits.md:166`). With 256 keys a draw looks at
about 256 rows; with 16, the kernel is 9× faster (3.56 ms), and still 3× the Rust
guest's `HashMap` at 256.

**What would fix it (compiler, runtime library):** an index beside the rows, a small
open-addressing hash table built when the map is decoded and kept as rows are added
(the rows stay in insertion order, as the language promises), so a lookup is one or
two probes; and one lookup for a read-modify-write, through `+=` on a key. That
should bring `maps` near the Rust guest's 1.2 ms. The map's decode and encode at a
run's start and end (not exercised here: the kernel empties its map) are the next
cost after that.

**Also seen:** the same `maps` kernel took 24.6 ms in the first measured run
(`bench/results/2026-11-19-0229-4ddd6ae.jsonl`, the Patina mod without `diag.pta`) and
32.4 ms in every run after it, each run steady within itself. The only difference is
what else the module holds, so the scan loop is sensitive to where its code lands.
An index removes the loop, and the question with it.

### `ints`: Patina's integer semantics, not its code (misses Lua 5.4 by a little)

Rust written with Patina's semantics, `checked_add` and `checked_mul` that fail on
overflow and `div_euclid` and `rem_euclid` that round down (`bench/kernels`,
`ints_checked`), runs in **25.95 ms** in the same sandbox: Patina's `ints` runs in
**26.24**. So Patina's code generation costs nothing here that LLVM would remove: the
2.36× is what the decided semantics cost in wasm (overflow fails the run,
`decisions.md:204`; `div` and `%` round down, B8). Native, the same checks cost 1.57×
(10.56 against 6.73 ms); in wasm, with no overflow flag to branch on, they cost 2.3×.
The checked multiply is not it: without it Patina is 3% faster.

**What would bring it under 5× against Lua 5.4 (compiler):** drop the checks it can
prove can't fire (a `for` loop's counter, which never passes its end), and lower `div`
and `%` by a positive constant without their run-time checks: by a power of two, they
are an arithmetic shift and a mask, exactly, with rounding down. Today every `%` and
`div` checks for a zero and a -1 divisor even when the divisor is the literal 2
(`patina-ir/src/lower.rs:2214-2260`), and a checked multiply divides to check
(`lower.rs:2306`).

**The fuel half matters more.** Patina's `ints` spends **1.20 billion** fuel where Rust
with the same checks spends **0.52 billion**, in the same time: 2.3× the operators for
the same work. Cranelift folds what Patina emits around a constant operand (`Eqz.I64
2i64`, `Eq.I64 2i64, -1i64`, the divisor's sign test, visible in `patina build --emit
pir`), but the meter counts every one of them before it does. Fuel is a mod's budget
(100 million a tick by default, `manifold-wasm-host-core/src/budget.rs:42`), so a
Patina mod spends its budget faster than its work warrants: 2.3× on `ints` against
Rust with the same checks, and across the kernels its fuel runs 2.1–5.3× the Rust
guest's where its time runs 1–2.4×. **Fix (compiler, cheap):** fold
constants and specialise checks with a constant operand when lowering, before the
meter ever sees them.

### `structs`: calls Patina doesn't inline, and the NaN rewrite (misses native)

With `V`'s methods written out by hand, the kernel takes **2.74 ms, the Rust guest's
time** (2.80). The rest of Patina's 6.80 ms is ten calls a step to `plus`, `times` and
`dot`, each returning three floats, which Cranelift doesn't inline across functions.
**Fix (compiler):** inline small functions and methods, the first job of the optimiser
the architecture plans and hasn't built (`compiler-architecture.md:216`). The other
half of the 6× to native is the sandbox's, below: the Rust guest is 2.5× native.

### `floats`: the sandbox, not Patina (misses Lua 5.4; Patina equals the Rust guest)

Patina runs `floats` as fast as the Rust guest (0.99×), so no change to Patina's
compiler moves this row. The Rust guest's 2.6× to native is Cranelift's code (1.89×)
and the engine's **NaN rewrite, +31%** on `floats` and **+68%** on `structs` (over the
metered module): it makes
every NaN a float operation could produce the canonical one, so the bytes are the
same on every host (`manifold-wasm-host/src/mod_instance.rs:320`,
`manifold-wasm-meter/src/nan.rs`), and does it after every float operation. **What
would fix it (engine, its call):** canonicalise only where a NaN's bits can be seen (a
store, a reinterpret, a value leaving the module), since arithmetic and comparisons
can't tell one NaN from another. That is a determinism decision for the engine's final
list, not something this job measured to be safe. The fuel meter costs little: 0–7%.

### `strings`: CPython's strings are C (misses CPython; Patina is at native speed)

Patina's `strings` is 1.18× native Rust and 0.44× the Rust guest (whose `format!`
machinery is 2.5× native in wasm before the sandbox adds anything). CPython is only
4.5× native here because the kernel spends its time inside CPython's f-strings and
`startswith`, which are C. The goal's premise, CPython 30–100× native, holds for code
written in Python, not for code that calls its built-ins; the same is behind CPython's
`maps` (a C dict). Nothing in Patina to fix.

## Gameplay: engine calls dominate, and Patina reaches them with less code

A scout's run is one search, about 112 position reads, a `min_by` and two synced vars:
47.7 µs in Patina, 70.1 in the Rust guest, about 0.4 µs a host call. The guest work
around the calls is what differs: 34,000 fuel a run in Patina, 272,000 in the Rust
guest, whose SDK decodes the search's rows into a `Vec`, decodes each position through
the generated bindings, and stages every scout's component for the system. So the
target holds with room, and it holds because Patina lowers straight onto the host
interface. (A Rust mod written against the raw bindings instead of the SDK could be
faster; that is not what a mod author writes, and not measured.)

## What it means for a mod

- Compute this heavy doesn't belong in one tick in either language: Patina's `ints`
  run is 3.4 ticks' fuel budget (12 before batch 1), the Rust guest's 2.3.
- A map used in a tight loop finds its keys through an index (since batch 1): 256
  keys cost about 1.2× a Rust `HashMap`. A map of fewer than 8 entries is looked
  through, which is as fast at that size.
- Small struct methods called in a hot loop cost nothing over their arithmetic: the
  compiler inlines them (since batch 1; a function of up to 12 instructions, with no
  loop).

## The compiler's share, fixed (batch 1, 2026-11-19)

The misses above that are the compiler's were taken one fix at a time
(`perf/opt-batch-1`; spec `perf-opt-1.md` in the review notes), each measured with
this harness on the same laptop, cores (0–3) and engine (`d3bc73a70b`). Patina's
median time of one run and its fuel, after each fix; the Rust wasm guest's for
reference (unchanged; from the last run):

| Kernel | before (`fb9de2e`) | + constants folded | + integer checks | + map index | + inlining | + tidy | Rust wasm guest |
|---|---:|---:|---:|---:|---:|---:|---:|
| `ints` | 26.44 ms, 1,195.9M | 24.00 ms, 772.9M | 17.54 ms, 338.9M | 17.93 ms, 338.9M | 17.36 ms, 338.9M | **17.36 ms, 328.1M** | 11.08 ms, 227.8M |
| `floats` | 23.30 ms, 359.8M | 23.12 ms, 320.8M | 22.78 ms, 252.5M | 22.82 ms, 252.5M | 22.99 ms, 252.5M | **22.99 ms, 252.5M** | 23.39 ms, 171.7M |
| `structs` | 6.88 ms, 118.8M | 7.12 ms, 81.3M | 6.89 ms, 81.3M | 6.93 ms, 81.3M | 3.01 ms, 48.3M | **2.79 ms, 45.6M** | 2.76 ms, 27.0M |
| `maps` | 32.54 ms, 490.3M | 24.31 ms, 488.0M | 25.48 ms, 484.8M | 1.45 ms, 36.5M | 1.41 ms, 36.5M | **1.39 ms, 36.1M** | 1.16 ms, 29.6M |
| `strings` | 3.31 ms, 84.6M | 3.27 ms, 80.2M | 3.23 ms, 78.3M | 3.47 ms, 78.3M | 3.23 ms, 78.3M | **3.29 ms, 78.3M** | 7.52 ms, 114.8M |

Results files: `bench/results/2026-11-19-0254-fb9de2e.jsonl` (before, this worktree),
`2026-11-19-0311-opt1-fold.jsonl`, `2026-11-19-0321-opt1-intchecks.jsonl`,
`2026-11-19-0326-opt1-index.jsonl`, `2026-11-19-0347-opt1-inline.jsonl`,
`2026-11-19-0436-opt1-tidy.jsonl`, one a column. A column whose fuel did not move
did not change that kernel's code; its time moved with where the module's code
landed and the machine (the Rust guest's `strings` moved 4% in the same run).

- **Constants folded** (`patina_ir::opt`, run on every lowered body): checks on
   constants (`2 == 0`, `2 == -1`, the sign of a literal divisor) and the `if`s they
   guard are worked out when the code is lowered, copies are read through, and sets
   and loads nothing reads are dropped, so the fuel meter no longer charges for what
   Cranelift removed. Fuel: `ints` −35%, `structs` −32%, `floats` −11%, `strings`
   −5%; times about the same, as expected (`maps`' time moved with where its scan
   loop landed, as noted above; its fuel is the scan's).
- **Integer checks the compiler can prove** (`Lw::int_op_const` and the facts the
   optimiser keeps): with a constant operand, `+`, `-` and `*` check only the side of
   the other operand's range that an int can pass (one comparison; `3 * n` no longer
   divides to check), and `div` and `%` by a power of two are an arithmetic shift and
   a mask, which round down for every int; by another constant they need no check
   and round down with one shift. A branch's condition is kept as a fact, so
   `i += 1` where `i < n` holds (`while i < n && …`) has no check at all. `ints` is
   now 1.58× the Rust guest, faster than Rust with the same checks in the same
   sandbox (26.0 ms, 520 million fuel), and spends 1.49× its fuel.
- **A map index** (`patina_ir::maps`): a map of 8 entries or more gets an index once
  a run's lookups have looked at twice its entries one by one: an open-addressing
  table of row numbers by the key's hash (a multiply for an int and a player, FNV-1a
  for a string's bytes), kept beside the rows in the run's memory, caught up with
  rows added since, carried to new rows, and dropped by a removal. Lookups answer
  what looking through answered; the saved map is its rows as before. `maps` is
  **22× faster** (32.5 to 1.45 ms) and spends 13× less fuel: 1.25× the Rust guest's
  `HashMap`. `m[k] = (m[k] ?? 0) + 1` still finds its key twice (`+=` through a key
  is decided, `scores[k, or: 0] += 1`, and not built): two probes where one would
  do, which the Rust guest's `entry` does not pay.
- **Small functions inlined** (`patina_ir::opt::inline`, when the module is linked):
  a function of the mod's source of at most 12 instructions, with no loop and no
  call of another source function, that does not wait and is not client code, is
  copied where the source calls it, then folded with its caller. Its faults keep
  their sites and lines, and the caller's line row stands again after it. `V`'s
  `plus`, `times` and `dot` are inlined into the spring: `structs` is **2.3× faster**
  (6.93 to 3.01 ms), level with the Rust guest (2.97 ms) and with the hand-inlined
  variant's time.
- **A tidy, and the index's own cost cut** (after the e2e gates were read against the
  run before the batch, `patina-verify 3546c72 full`): an inlined body's `return`
  leaves no `br 0` behind it (a unit of fuel a call, and the block can be spliced),
  `eqz` of an integer comparison read once is the opposite comparison (a `while`'s
  test, one operator a turn), and a lookup in a map of fewer than 8 entries is the
  look through it always was behind one test, the header's two new fields zeroed or
  moved eight bytes at a time, and a large map with no index yet looked through with a
  pointer to its end (four operators a row fewer than before). `structs` reaches the
  Rust guest (2.79 against 2.76 ms); `ints` −3% fuel.
- **An empty map read from its part makes no rows** (the codec), as a map nothing was
  ever put in: no rows, header or table to make for a map with nothing in it. The
  kernels do not see it (`2026-11-19-0603-opt1-final.jsonl` is the column before, to
  the run's noise); gameplay does: the auction's mail timer with its maps empty spends
  753 fuel where it spent 1,122.

**In the engine suites** (the release gates, the same engine, against the run before
the batch, `patina-verify 3546c72 full`): a questbook `happened` run −12% and its 1,000
players' window −5%; a crops catch-up run −10%; the auction's sell −5 to −7% and buy
−2 to −4%, and adding a thousand entries to a map of 1,000 to 65,536 43–72× less (27.4
million fuel to 0.63 million at 1,000). Every gated run spends less fuel but one: a run that
reads one key near the front of a map of 1,000 or more with no index yet spends 42
more of its 0.25 to 22.5 million (the index's bookkeeping, which a lookup further in
repays). Some gates are a difference of two runs (a call's cost: the handler with the
call less the loop alone); a few of those differences rose by 1 to 9 fuel because the
loop alone fell further, while both runs fell. No gate rose: each was re-set at the
lower of its pin and the batch's measure.

## Criterion 4's cost items (2026-11-21)

The costs the earlier rungs measured and left for later (FINAL-LIST C04–C08,
`docs/patina-1.0.md` section 4), each fixed or accepted on `perf/cost-items`
(spec `cost-items.md` in the review notes), measured with the release gates on the
same laptop (CPUs 0–3, the lease alone) against engine `cf51a64ea5`, before
(`d0f4149`) and after:

| Run (release gate) | Before | After | |
|---|---:|---:|---:|
| questbook: a `happened` run, 1 open quest | 5,649 | 2,793 | −51% |
| questbook: a `happened` run, 5 open quests of 2 tasks | 33,066 | 12,825 | −61% |
| questbook: a run that completes a quest | 28,929 | 12,147 | −58% |
| questbook: a `counts` call and its guard | 1,226 | 439 | −64% |
| questbook: a claim, two rewards | 13,043 | 9,975 | −24% |
| questbook: 100 players, the mod's fuel over the window | 92.45M | 44.17M | −52% |
| questbook: 1,000 players, the same | 923.6M | 440.8M | −52% |
| magpie: a target call (`nest`, a setting's entity) | 2,484 | 1,913 | −23% |
| magpie: a score call, the favourite | 3,374 | 2,203 | −35% |
| magpie: a score call, a dull drop | 2,944 | 2,797 | −5% |
| magpie: a task's start / resume / stop, `on given` | 4,376 / 4,731 / 3,726 / 3,039 | 3,805 / 4,122 / 3,155 / 2,469 | −13 to −19% |
| rope: an entity walked with an empty `on frame` | 771 | 239 | −69% |
| rope: a further rope | 1,177 | 879 | −25% |
| crops: a catch-up's block system around its handler (992) | about 2,490 | about 1,360 | −45% |
| crops: the growth tick at 1,000 / 100,000 blooms, a tick | 231 / 10,255 | 172 / 9,209 | −26% / −10% |
| auction: a run reading one key of a grown map of 1,000 / 65,536 | 254,930 / 22.54M | 144,954 / 11.85M | −43% / −47% |

- **Quest chapters decoded on every run (C06): fixed.** A mod that reads one kind of
  data keeps its decoded entries between runs: the first run at a `revision` decodes
  them into a region of memory that every later call's heap goes around, and later
  runs, and later reads in the same run, give that list without asking the engine
  until a data edit moves the revision. The revision is the engine's own ("a guest that
  caches decoded entries compares it"); module memory survives between successful
  runs. A mod that reads two or more kinds decodes them every run.
- **A data record's trait values decoded at every call: fixed (trait-values-in-data).**
  The kept entries held each trait value as its struct's name and bytes, so every call
  through one (each task's `kind.counts(…)` at each happening) compared the name with
  each offering struct, allocated and decoded the struct. A kept kind's trait values are
  now decoded with it, once a revision, into their struct's place and cells; a call
  branches on the place. A trait value in bytes (made from a struct, or in data a mod
  doesn't keep) is worked out once a call by one function per trait, where each call
  site carried the compare and the decode for every offering struct. questbook_load at
  release, engine `9d6c963cf2`: the counts call 439 → 104; a happened run of 1 quest
  2,793 → 2,458, of 5 quests 12,825 → 8,805; a completion 12,147 → 10,313; a claim
  9,975 → 9,544; 1,000 players over the window 440.9M → 360.8M (−18%). The questbook
  ships 92 bytes smaller (74,637); a kind whose entries hold trait values reads in 145
  bytes more (2,035), and a trait call site is smaller (258 / 34, was 301 / 111).
  Merged in batch Q2 with batch P's optional `TaskEntry.was` (~9 fuel a task), on bulk-18
  the gates read and hold: the counts call 113, a happened run of 1 quest 2,467, of 5
  quests 8,913, a completion 10,376, a claim 9,544; 1,000 players 361.8M.
- **Item settings decoded on every read (C05): fixed for settings.** An asset setting
  (an item, a sound, an effect, a list of them, an optional one) is kept as its dense id
  until code reads it, and turned into its key then, once for the run; the key's answer
  goes in the module's one answer area, not the run's heap. A run that reads other
  settings pays nothing for it. Not built: item values keeping their ids through a
  comparison (`drop.kind == favourite` still compares two keys); the dull-drop score is
  why the magpie's idle figures move little.
- **A client run reading every part (C07): fixed.** A client run loads the parts its
  body reads (its access summary, as a server run's) and writes its vars back only when
  it changes one.
- **Maps decoded whole and searched in order (C04): the compare fixed; whole decoding
  accepted.** The write-back compares a part's bytes with the bytes it started from to
  see whether it changed; that compare, and every text `==`, goes eight bytes at a
  time, then four, then one by one. Since perf-opt-1 a map of 8 or more entries has an
  index. What is left is O(entries): a run that reads a map decodes it all (141 fuel an
  entry for an int map), and a run that writes one encodes it all; both wait on the
  engine writing and syncing a map per entry (E33). A sell at 250 listings is 194,564
  or 197,087 fuel by the boot (a seller's lasting id takes nine or ten bytes in each
  row), the same before and after.
- **The polish list (C08).** A negative number in a `for` loop's list (`-1`) is a
  literal, not a slot; two write-back passes per call on another entity were already
  gone (a call's guard says whether its code can come back to the caller's frames);
  the catch-up system's cost around its handler is the compare above's. Accepted as
  bytes, not fuel: one refusal table, one settle routine and one property helper per
  module, a further map write (288 bytes), a further request handler (493), `now()`
  (239). A frame cache and words out of the module wait on the owner's "not now" and
  "later". brush-strata's 3.1% is Enki's SDK.
- **Bytes.** The compare is 83 bytes in every mod; keeping asset settings as ids 72 to
  167 in a mod with one; keeping a kind of data 398 in the questbook; a client run's
  narrower load 65 fewer in the grapple's rope mod.

## Hot reload, compile tiers and calls between mods (criterion 4, 2026-11-21)

Measured on the same laptop, pinned to CPUs 0–3, the lease alone, `power-check` first,
against the slice engine `cf51a64ea5`; patina-lang `perf/criterion-4` (main `d0f4149`).

### Hot reload, as a release gate

Sub-second hot reload is now a release gate (`e2e/manifold/release-gates.sh`, rung
`crit4`), native and in the browser, each at what was measured and a tenth.

**Native: the questbook** (`e2e/manifold/tests/reload_load.rs`). The largest example
(467 lines; 71,676 bytes shipped, 88,427 with names as the watch builds it) runs in a
development session with one player. Seven saves are made, each a new edit (a
warning's text, stamped with the run's clock, so no compile cache answers it). Each is
timed by its parts:

| Part | What it is | Median (range), three runs | Gate |
|---|---|---|---|
| Build | the compiler's build of the save, in the session `patina watch` holds open | 15.1, 15.2, 15.8 ms (14.7–16.4) | 18.4 ms (17.4 until batch P) |
| Seen | the engine's code watch finding the written component (it looked every 500 ms) | 414, 414, 424 ms (323–434) | none: 0–500 ms whatever the code |
| Reload step | the server's step that takes the save: reads the folder, meters and compiles the component with Cranelift, instantiates it, moves the state across, runs the tick | 34.9, 35.0, 49.1 ms (34.0–50.2) | 54.0 ms |
| Save to live | the three added up | 470, 470, 474 ms (372–500) | under 1 s, every save |

A plain step with the player is 2.5–2.8 ms, so the reload costs a step of about 32 or
47 ms. That step takes about 35 ms or about 49 ms, both in every run (the cause isn't
found; neither mode is near a gate). A run's median can land on either, so the gate's
measure is the higher: 49,125 µs. Compiling the questbook is 20–24 ms of it
(Cranelift, below). A fourth run with the gates set passed: build 15.3 ms, reload step
35.5 ms. The gates and the watch's whole interval add up to 572 ms (18.4 + 500 + 54.0),
under a second, and each run's saves were seen at about the same point in the watch's
interval (the next save follows a reload by about 80 ms), near its worst.

**Since 747 (batch W, 2026-11-22): the file system wakes the code watch.** The owner's
call: one compile tier (Cranelift) for 1.0, and a code watch the file system wakes
instead of the 500 ms poll (engine `dcfb453c23`, `manifold_server::code_watch`). The
watch waits on the folders holding a dev mod's component, manifest, `persist.ron` and
item files, takes a save once its files have been still for 20 ms (`SETTLE`: the
compiler writes a package back to back, the component last), and looks every 500 ms
only where no file-system watcher starts. Remeasured the same way (the questbook on the
base library, bulk-21 `ff15deb6ab` with that commit, base `1d5d778`, no CI on the
machine):

| Part | Median (range), three runs | Gate |
|---|---|---|
| Build | 23.2, 22.6, 23.2 ms (21.1–23.6) | 25.2 ms (re-set in batch U for the base library, rung 18) |
| Seen | 21.2, 21.2, 21.3 ms (20.3–21.6): the 20 ms settle and about 1 ms of handoff | 23.4 ms |
| Reload step | 33.9, 35.1, 34.0 ms (33.0–37.1) | 54.0 ms |
| Save to live | 78.2, 78.4, 78.6 ms (76.5–80.6) | under 1 s, every save |

A save is live about 390 ms sooner (78 ms where it was 470). The watch's part is now
gated like the other two, and the three gates add up to 103 ms (25.2 + 23.4 + 54.0).
The reload step took its lower mode (about 34 ms) in all 21 saves.

The build's gate was re-set in batch P (2026-11-21) for a decided feature's cost:
versioning-1's rename code in the questbook's script (Q7, O5), compiled on every save,
makes the build about 5% slower, and the compiler's own changes at most about 1.5%. The
measure is the old one scaled by that share only (15,799 µs x 1.06 = 16,747, gate
18,421), from an A/B/C run alternately on one machine state: main 17.1 and 17.3 ms,
batch P's head 18.2 and 18.1 ms, that head with main's questbook 17.1 and 17.5 ms.

**In the browser: the grapple** (`e2e/manifold/tests/browser_reload.rs` with
`e2e/browser/reload.mjs`). The grapple with its rope is the largest example a browser
runs (about 13,500 artifact bytes; the questbook has no client code to swap). It runs
as a dev mod on the engine's harness host, and a headless, muted Chromium page on the
no-game page joins it. Fifteen saves a run, each a new value of the rope's sag, each
timed from inside the page:

| Part | What it is | Median (range), three runs | Gate |
|---|---|---|---|
| Build | the compiler's build of the save | 7.9, 7.9, 8.2 ms (7.2–9.9) | none |
| Announced | from the save to the page hearing the server announce the reload: the host's 500 ms code watch, then its reload | 186, 201, 216 ms (145–687) | none: the watch's interval |
| The page's work | what the page measures itself (`reloadCosts`): the fetched artifact checked, its glue generated in the page's worker, instantiated by jco; wall time on the page's main thread | 60, 67, 78 ms (48–120) | 102 ms |
| Announced to live | the artifact's fetch, the page's work, and the wait for a tick boundary | 90, 101, 120 ms (83–156) | none |
| Save to live | the build, then the save to the page running the new code | 304, 306, 308 ms (257–812) | under 1 s, every save |

The page's work has a floor of about 50 ms in every run, with saves above it up to
twice that. Runs' medians spread wider than a tenth: seven runs gave 60–93 ms (the
first four at seven saves a run; one of them, gated at 82.5 ms, measured 93 ms and
failed). The cause isn't found. The page's frames held 16.7 ms throughout (timed in
each run), so the work does not wait behind long frames. The likeliest source, not
shown: the page draws with SwiftShader, in software, on the same four pinned cores
(`release-gates.sh` pins the test and everything it starts). The gate's measure is
therefore the highest of all seven runs' medians, 93 ms, and the gate (102 ms) catches
a regression of about a third over a typical run, not a tenth. A run with the gate set
passed (60 ms). Timing the page's own work in the engine, without its main thread's
waits, would allow a tighter gate.

The harness host is a debug build (`canary-mp-host`, as `e2e/browser/build-bundle.sh`
builds it), so "announced" holds a debug server's reload: the slowest saves, about
810 ms, waited most of the watch's interval and then about 150 ms for the host.

**What a pass means.** In both, every save must be live within a second (asserted on
each). Natively the build, the watch's part and the reload step are each gated, and the
three gates must add up to under a second (asserted too; until 747 it was the two gates
plus the watch's whole 500 ms interval). In the browser the page's part, the one a
player's machine pays, is gated; its "announced" part now holds the file-system-woken
watch too, not yet remeasured there.

### The two compile tiers: what Winch would buy

The goals plan Winch (Wasmtime's baseline compiler) while editing and Cranelift at
publish; the engine compiles everything with Cranelift. Winch's win is measured
without changing the engine (`e2e/manifold/tests/compile_tiers.rs` and
`bench/compile-tiers`): the bytes the engine compiles for each example, compiled on the
game-module sandbox's configuration with the engine's Wasmtime 48 (Cranelift) and with
Wasmtime 44.0.1's Cranelift and Winch (44 is the newest with Winch on hand; its
Cranelift is within 8% of 48's on every example). The median of seven compiles:

| Example | Bytes compiled | Cranelift 48 | Cranelift 44 | Winch 44 |
|---|---|---|---|---|
| questbook | 111,479 | 20.1 ms | 20.9 ms | 6.3 ms (3.3× faster) |
| crops | 74,327 | 12.1 ms | 11.3 ms | 5.1 ms (2.2×) |
| koth | 55,820 | 8.9 ms | 8.5 ms | 3.2 ms (2.6×) |
| nova | 46,499 | 7.1 ms | 6.6 ms | 3.7 ms (1.8×) |
| beltworks | 43,673 | 7.0 ms | 7.3 ms | 3.2 ms (2.3×) |
| coin | 42,528 | 6.9 ms | 6.4 ms | 4.2 ms (1.5×) |
| grapple, with its rope | 42,317 | 6.2 ms | 5.8 ms | 3.3 ms (1.7×) |

Winch's code runs slower: the speed kernels 1.06× (ints), 1.28× (maps), 1.30×
(structs), 1.39× (strings) and 1.43× (floats). Winch 44 has no tail calls; its engine
is the sandbox's without them, and no Patina component uses one.

On the largest example, Winch would make a save live about 14 ms sooner (a reload step
of about 21–35 ms instead of 35–49 ms), where save to live is 372–500 ms, most of it
the code watch's 500 ms poll. The engine ask (a tier per load path) is specced for the
owner with that number, beside a code watch woken by the file system, which would take
off far more. The owner decided (747, batch W): one tier, Cranelift, for 1.0, and
the file-system-woken watch, which took save to live from about 470 ms to about 78 ms
(above). Winch's 14 ms would now be about a sixth of a save's time to live; it is not
built.

### Calls between mods, in the browser

The goals projected a call into another mod at 0.5–2 µs in the browser; it is measured
now (`bench/browser-calls`). A callee mod offers two functions, `add` (stores a var) and
`read` (answers), two ways: on each joining player's `Tally` (a direct call on another
entity's component) and as its world `Ledger`'s trait `Tallying` (reached through
`world.all`). Caller mods loop 2,000 turns a second, and one call is the loop less the
same way's empty loop, over 2,000, from the server's own cost ledger (the median of
three readings a window apart). Natively the same mods run in a headless server
(`e2e/manifold/tests/call_costs.rs`); in the browser, in browser singleplayer, the
server in the page's worker, on a page with the mods baked in.

| A call into another mod | Native | Browser |
|---|---|---|
| Direct, the callee stores a var | 2.09 µs (3,857 fuel) | not run (below) |
| Direct, the callee only answers | 1.57 µs (3,240 fuel) | not run |
| Through the trait, stores | 2.02 µs (1,988 fuel) | 19.4 µs |
| Through the trait, only answers | 1.48 µs (1,371 fuel) | 14.8 µs |
| The empty loop of 2,000 turns (the trait way's) | 52–57 µs a run | 343–371 µs a run |

In the browser a call through the trait costs about ten times native, and seven to
forty times the projection. Most of it is inside the callee's own entry: the ledger's
rows give about 12.7 µs a store and 8.2 µs an answer there. It isn't broken down
further: the browser's ledger counts no fuel (every row reads 0), and the time between
the two instances (jco's glue in the page's worker) isn't timed on its own. A few calls
per event stay small (20 calls are 0.4 ms); a tight loop over another mod's function is
the risk the goals named, and in the browser it is ten times the native one.

**The direct way doesn't run in browser singleplayer.** The page's server never tells
the baked server mods of the local player's join: no `player_joined` handler runs (the
callee gives no tally and the callers keep no player) and no script problem is
reported. The trait way needs no player, so the browser is measured through it, and the
direct way is reported as not run until the engine delivers the join there.

## Not measured, and what this doesn't say

- **One machine.** The browser host's compute (V8, the same bytes) and the Windows
  desktop aren't measured; their ratios may differ. The browser's hot reload and its
  calls between mods are measured (above). Winch, the baseline tier the goals plan for
  editing, is measured as a proxy, on Wasmtime 44 rather than the engine's 48 ("The two
  compile tiers"); the game-module sandbox compiles with Cranelift.
- **One size per kernel**, a few to tens of milliseconds a run. A run's strings are
  never freed until it ends; a run that makes many more would meet the 64 MiB run
  memory first. Not measured.
- **The Rust guest's `scouts`** uses the SDK as a mod author would; not a hand-tuned
  Rust floor.
- GDScript and Luau: not installed, not measured. They are the owner's installs
  (`sudo pacman -S luau godot`); `bench/run.sh` runs their rows once they are.

## How to rerun it

```sh
bench/run.sh            # build (release), then every row pinned, 3 warm-ups and 9 runs
bench/run.sh --check    # each row once: do the answers agree?
```

`BENCH_CPUS` changes the cores (default `0-3`), `CARGO_MOD` the packer that builds the
Rust guest (default: the linked engine's `target/test-fast/cargo-mod`; it must say the
engine's commit, and the script refuses one that doesn't). It needs `python3`,
`lua5.4`, `luajit`, the wasm32 target, and what the e2e workspace needs
(`e2e/manifold/README.md`). Where `~/.local/bin/power-check` exists it runs first and
a throttled machine refuses the run. Each run writes `bench/results/<date>-<head>.jsonl`
(a `--check` run's file is not kept) and prints these tables (`bench/table.py`).
On the laptop, with the build cached: about 3 minutes, most of it CPython and Lua 5.4;
a cold engine build adds about 20.

Criterion 4's measures (above), each pinned and on the lease alone:

```sh
e2e/manifold/release-gates.sh crit4     # the reload gates, compile tiers and native calls
cd bench/compile-tiers && cargo build --release --offline && \
  taskset -c 0-3 target/release/patina-bench-compile-tiers ../../target/compile-tiers \
    ../target/wasm32-unknown-unknown/release/patina_bench_kernels_wasm.wasm
```

A timed gate row that took the mean of one short window (tower_load's firings,
freeze's call across mods, rope_load's frames) is measured as three independent windows
and held by their median, each window as long as the one window was; the row prints its
three windows (ENG-363). One disruption on a pinned CPU moves one window and can't fail
the row; a regression moves all three. tower_load gives each window a rig of its own,
since the engine's cost ledger is a rolling 600 ticks with no reset. Rows that already
took several samples (the browser loads, the reloads, the brushes) keep their median or
least; fuel rows, deterministic, are unchanged.

`release-gates.sh`'s `compile_tiers` writes `target/compile-tiers/` first, and the
kernels module is `bench/kernels-wasm` built for wasm32 at release. The browser's calls
are `bench/browser-calls` ([its README](../bench/browser-calls/README.md)); the browser
reload gate needs what `e2e/browser/build-bundle.sh` builds.

The speed test is not a release gate (`e2e/manifold/release-gates.sh`): it is
`#[ignore]`d and only `bench/run.sh` runs it. A gate on it would hold the ratios to
the Rust guest (they move less than the times), and add under a minute to a rung's
full verification (the test runs in 5 seconds; the Rust guest builds in about a
minute cold, a second warm).
