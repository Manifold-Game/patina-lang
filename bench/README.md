# The speed benchmark's neutral rows

Five compute kernels in native Rust, Lua 5.4 and LuaJIT, Luau, CPython and GDScript: the
rows any host's figures are read against. Each row prints one JSON line a kernel. A host
adds its own rows (Patina in its sandbox, a Rust guest): Manifold's run of the whole
benchmark, its tables and what they mean are in the
[patina-manifold](https://github.com/Manifold-Game/patina-manifold) repository
(`bench/run.sh`, `docs/performance.md`), which reads these files through its `core/` link.

| Path | What it is |
|---|---|
| `kernels/` | The five kernels in Rust: one source for the native row and any Rust guest |
| `native/` | The native row: each kernel timed in-process |
| `kernels-wasm/` | The kernels as a bare wasm module, for taking a sandbox's costs apart |
| `python/kernels.py` | The CPython row |
| `lua/kernels.lua`, `lua/run.lua` | The Lua 5.4 and LuaJIT rows (one source) |
| `luau/run.luau` | The Luau rows, interpreted and `--codegen`, over `lua/kernels.lua` |
| `gdscript/kernels.gd` | The GDScript row (Godot 4, `--headless`) |

This folder is its own workspace: the compiler's workspace never builds it.

```sh
cargo run --release -p patina-bench-native      # in bench/
python3 -I python/kernels.py
lua5.4 lua/run.lua lua/kernels.lua
```

`BENCH_WARM` and `BENCH_RUNS` set the warm-up and measured runs (3 and 9).
