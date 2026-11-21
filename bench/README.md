# The speed benchmark

Patina against native Rust, the same Rust as a wasm guest in the engine's sandbox,
LuaJIT, Lua 5.4 and CPython, on five compute kernels and one gameplay workload. The
results, what they mean and how to read them are in
[docs/performance.md](../docs/performance.md).

| Path | What it is |
|---|---|
| `kernels/` | The five kernels in Rust: one source for the native row and the Rust guest |
| `native/` | The native row: each kernel timed in-process |
| `rust-guest/` | The Rust wasm guest, a mod built by the engine's `cargo-mod` |
| `patina/` | The Patina mod: the kernels, the scouts and an idle timer |
| `python/kernels.py` | The CPython row |
| `lua/kernels.lua`, `lua/run.lua` | The Lua 5.4 and LuaJIT rows (one source) |
| `luau/run.luau` | The Luau rows, interpreted and `--codegen`, over `lua/kernels.lua`; run where `luau` is installed |
| `gdscript/kernels.gd` | The GDScript row (Godot 4, `--headless`); run where `godot` is installed |
| `../e2e/manifold/tests/speed.rs` | Patina and the Rust guest in one headless server |
| `run.sh` | Builds and runs every row, pinned; writes `results/` and prints the tables |
| `table.py` | The tables from a results file |
| `results/` | One file a run, one JSON line a row |
| `compile-tiers/` | Cranelift against Winch on the bytes the engine compiles ([performance.md](../docs/performance.md), "The two compile tiers") |
| `browser-calls/` | A call between two Patina mods, native and in the browser ([its README](browser-calls/README.md)) |

```sh
bench/run.sh            # measure (the machine to itself)
bench/run.sh --check    # each row once: do the answers agree?
```
